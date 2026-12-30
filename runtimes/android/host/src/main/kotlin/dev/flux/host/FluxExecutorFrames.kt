package dev.flux.host

import dev.flux.host.shadow.applyFrame
import dev.flux.host.vm.TableStringResolver
import dev.flux.host.wire.StringInterning
import dev.flux.host.wire.WireError
import dev.flux.host.wire.toKitValue
import dev.flux.host.wire.toVmValue
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/**
 * Frame intake for [FluxExecutor] (FLUX-088 slice 14): the state root stays in
 * `FluxExecutor.kt`; this module owns the off-dispatcher wire decode and the
 * frame-application pipeline — handler-registration, string-table promotion and
 * the error-banner semantics of Appendix E §E.6.
 */

/**
 * Applies a raw frame off the reactive dispatcher, then refreshes views.
 *
 * Must be called on the reactive dispatcher (see [FluxExecutor.receiveFrame]). The
 * frame is deserialized off that dispatcher first (so a malformed frame surfaces an
 * error rather than throwing through the transport), then every stateful step runs
 * confined to [FluxExecutor.reactiveDispatcher].
 */
@MainThread
public fun FluxExecutor.receiveFrameBytes(bytes: ByteArray) {
    vmScope.launch {
        // FLUX-062: a DevTools command (`0x11`) rides the same socket as the
        // tree frames but is NOT one — `FrameDeserializer.deserialize` rejects
        // it as an unknown kind, which used to raise a WIRE banner on every
        // debugger command. Route it to the VM execution gate instead; it can
        // never touch the shadow tree.
        if (isDebugCommandFrame(bytes)) {
            applyDebugCommand(bytes)
            return@launch
        }
        val frame =
            try {
                dev.flux.host.wire.FrameDeserializer.deserialize(bytes)
            } catch (e: WireError) {
                withContext(reactiveDispatcher.dispatcher) {
                    onError?.invoke(FluxError(kind = FluxErrorKind.WIRE, message = e.message ?: "wire decode error"))
                }
                return@launch
            }
        // Everything stateful runs confined to the reactive dispatcher (R-graph).
        withContext(reactiveDispatcher.dispatcher) {
            // Housekeeping frames (Heartbeat/InternString/StringInterned) carry no
            // tree data and must not clear an existing error banner (Appendix E §E.6).
            if (frame.isControl) return@withContext
            // A server compile error (Appendix D §D.12.3) keeps the last good tree
            // on screen and raises the unified error; we never touch the shadow tree.
            val serverFailure = frame.serverError
            if (serverFailure != null) {
                serverError = serverFailure
                onError?.invoke(serverFailure)
                return@withContext
            }
            registerFrameHandlers(frame)
            if (frame.stateDelta.isNotEmpty()) {
                signals.seed(frame.stateDelta.map { (id, v) -> id to v.toKitValue(stringResolver::resolve).toVmValue(stringIndex) })
            }
            val root =
                runCatching { shadowTree.applyFrame(frame, this@receiveFrameBytes) }
                    .onFailure {
                        onError?.invoke(
                            FluxError(
                                kind = FluxErrorKind.RUNTIME,
                                message = it.message ?: "tree apply failed",
                            ),
                        )
                    }
                    .getOrNull()
            onTreeChanged?.invoke()
            if (root == null && frame.fullTree) {
                // `runCatching` above already reported the underlying failure via
                // `onError` (if any); the "no root node" case is reached when
                // the Init frame genuinely lacks a root node, which the apply
                // failure would have already surfaced.
            }
        }
    }
}

/**
 * Registers every handler definition carried by [frame].
 *
 * **Last-wins hot-swap (T7 / G1):** a re-registration overwrites any prior
 * binding for the same id so a dev-mode logic edit takes effect on the next
 * tap. (The prior code `continue`d on `containsKey`, which froze stale
 * closures and contradicted its own "hot-swapped closure wins" comment.)
 *
 * The frame's string table is also promoted into the VM's [TableStringResolver]
 * and the O(1) [StringInterning] index for `STR_LEN`/`STR_CONCAT` and event dispatch.
 */
internal fun FluxExecutor.registerFrameHandlers(frame: dev.flux.host.wire.FluxFrame) {
    files = frame.files
    serverError = null
    if (frame.strings.isNotEmpty()) {
        stringResolver = TableStringResolver(frame.strings.associate { it.id to it.text })
        stringIndex = StringInterning.fromEntries(frame.strings)
    }
    val blob = frame.bytecodeBlob ?: return
    if (blob.len == 0) return
    for (def in frame.handlers) {
        val start = def.closure.bytecodeOffset.toInt()
        val len = def.closure.bytecodeLen.toInt()
        val absStart = blob.offset + start
        if (start < 0 || len < 0 || absStart + len > blob.data.size) {
            onError?.invoke(
                FluxError(
                    kind = FluxErrorKind.WIRE,
                    message = "handler ${def.handlerId}: bytecode range out of bounds",
                ),
            )
            continue
        }
        // Retain the wire ClosureRef (span + ADR-0057 excerpt) so a later VM
        // fault on this handler maps to its `.flux` source offline.
        handlerRefs[def.handlerId] = def.closure
        // Last-wins: overwrite, never skip on re-registration (T7). The decode
        // is cached here (R3) so subsequent taps reuse it; a malformed handler
        // falls back to empty and the dispatch path re-decodes (surfacing the
        // fault the same way it always did).
        closures[def.handlerId] = decodeClosure(blob.data.copyOfRange(absStart, absStart + len))
    }
}
