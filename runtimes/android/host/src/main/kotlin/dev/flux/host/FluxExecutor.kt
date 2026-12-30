package dev.flux.host

import dev.flux.host.shadow.ShadowTree
import dev.flux.host.shadow.reconcileDirty
import dev.flux.host.signal.SignalGraph
import dev.flux.host.transport.FluxTransport
import dev.flux.host.transport.HttpOkHttpTransport
import dev.flux.host.vm.CapabilityRegistry
import dev.flux.host.vm.FluxBytecodeVM
import dev.flux.host.vm.FluxValue
import dev.flux.host.vm.HttpRequestStore
import dev.flux.host.vm.HttpTransport
import dev.flux.host.vm.Instruction
import dev.flux.host.vm.NativeCapabilityHost
import dev.flux.host.vm.DevNativeCapabilityHost
import dev.flux.host.vm.PermissionChecker
import dev.flux.host.vm.AllowAllPermissionChecker
import dev.flux.host.vm.StringResolver
import dev.flux.host.vm.TableStringResolver
import dev.flux.host.vm.VmResult
import dev.flux.host.vm.makeHttpResolver
import dev.flux.host.wire.FileEntry
import dev.flux.host.wire.StringInterning
import dev.flux.ui.FluxExecutor as KitExecutor
import dev.flux.ui.HandlerEvent
import kotlin.coroutines.EmptyCoroutineContext
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.SupervisorJob

/**
 * The host executor: the single hub that ties the VM, signal graph, shadow tree
 * and transport together.
 *
 * **Module layout (FLUX-088 slice 14, split of the former 773-line
 * `FluxExecutor.kt`):** this file is the executor's state root — constructor,
 * reactive-core state, the `KitExecutor` overrides and the nested
 * [Closure]/[LifecycleHooks] vocabulary — and the per-responsibility modules
 * keep the split invisible to every consumer (same package, `pub use`-equivalent
 * top-level extensions):
 *
 * - [`FluxExecutorAsyncResolver`] — the ADR-0044 future-resolver vocabulary
 *   ([AsyncResolver], passthrough / delay / capability-keyed strategies).
 * - [`FluxExecutorFrames`] — off-dispatcher wire decode + frame application
 *   (handler registration, string-table promotion, error-banner semantics).
 * - [`FluxExecutorDispatch`] — adapter-event dispatch, the shared dirty-subset
 *   reconcile (R1/ADR-0027), debug-gated trace emission, VM-fault mapping.
 * - [`FluxExecutorAsync`] — the ADR-0044/0045 resumable `AWAIT` loop.
 * - [`FluxExecutorIntern`] — dynamic string interning against the dev server
 *   (brittleness 4d, INV-1 canonicality).
 * - [`FluxExecutorClosures`] — closure table + node lifecycle hooks.
 *
 * **Threading (ADR-0027 R-graph, brittleness 9).** The reactive core — signal
 * graph, string resolver, closure table, and shadow-tree mutations — is confined
 * to a single injected [ReactiveDispatcher] (production: [ReactiveDispatcher.Main],
 * i.e. the Android main thread; tests: [ReactiveDispatcher.Test] over a
 * [kotlinx.coroutines.test.StandardTestDispatcher]). FluxFrame bytes are deserialized
 * off that dispatcher ([vmScope]/`Default`); every stateful step afterwards runs
 * `withContext(reactiveDispatcher.dispatcher)`. [dispatch] and [receiveFrame] are
 * annotated [MainThread] so the Kotlin compiler rejects any off-main call,
 * mirroring Swift's `@MainActor`. This makes the two hosts share one threading
 * story.
 *
 * **Dynamic string interning (brittleness 4d).** Strings that the wire string
 * table did not carry are interned by a suspendable RPC: the host sends
 * `InternString` to the dev server and suspends for `StringInterned`, caching the
 * canonical id (always `< STRING_ID_CANONICAL_CEILING`) in [stringIndex] and the
 * VM's [stringResolver]. The host never synthesizes a canonical string id
 * locally — the hash-based synthetic fallback is removed.
 *
 * **Trace compile-out (brittleness 8d).** Every trace emission is guarded by
 * [BuildFlags.DEBUG]; the `trace` sink is only consulted under debug, so R8 strips
 * the call sites from release builds (INV-2: the hot path pays nothing in
 * production).
 *
 * @property shadowTree the render tree the executor drives.
 * @property signals the signal graph the VM reads/writes (also the VM's [dev.flux.host.vm.SignalStore]).
 * @property transport the dev-mode frame transport.
 * @property reactiveDispatcher the single dispatcher all stateful work is confined to (R-graph).
 * @property vmScope the scope for off-main frame deserialization.
 */
public class FluxExecutor(
    internal val shadowTree: ShadowTree,
    internal val signals: SignalGraph,
    internal val transport: FluxTransport,
    internal val vmScope: CoroutineScope = CoroutineScope(SupervisorJob() + kotlinx.coroutines.Dispatchers.Default),
    internal val reactiveDispatcher: ReactiveDispatcher = ReactiveDispatcher.main(),
    /** The injectable seam for real device-OS capability bodies (FLUX-045). The
     * pure-JVM `:host` core supplies no real OS calls; the app shell passes
     * [AndroidNativeCapabilityHost] here. Defaults to [DevNativeCapabilityHost]
     * (dev echoes) so headless unit tests need no emulator. */
    private val nativeHost: NativeCapabilityHost = DevNativeCapabilityHost(),
    /** The `(capId, methodId) → impl` table for `CALL_CAP`. Built from the dev
     * capability set (which includes `RouterNav.navigate` (3,1)) so the live host can
     * drive real navigation; the unit-test oracle uses [CapabilityRegistry.default]
     * or a custom registry instead. The [nativeHost] is threaded in so the FLUX-045
     * concrete caps (6..=11) perform real OS calls when a real host is supplied. */
    internal val capabilities: CapabilityRegistry = CapabilityRegistry.makeDev(nativeHost = nativeHost),
    /** The OS-permission gate for `CALL_CAP` (FLUX-049). Defaults to
     * [AllowAllPermissionChecker]; the production host injects a real checker
     * (`ContextCompat.checkSelfPermission`) so a denied grant surfaces as a red
     * banner rather than a crash. */
    internal val permissions: PermissionChecker = AllowAllPermissionChecker,
) : KitExecutor {
    /** Invoked on the reactive dispatcher after a successful frame application. */
    public var onTreeChanged: (() -> Unit)? = null

    /**
     * Invoked (on the reactive dispatcher) when a VM fault, wire error, or
     * server compile error occurs. Carries the unified [FluxError] (FLUX-075 /
     * ADR-0057) with kind, message, optional source span + excerpt.
     */
    public var onError: ((error: FluxError) -> Unit)? = null

    /**
     * The most recent server-side compile/type error (delivered via an `Error`
     * 0x03 frame), surfaced as a banner while the last good tree stays on screen
     * (Appendix E §E.6). `null` until a recompile fails.
     */
    public var serverError: FluxError? = null
        internal set

    /**
     * Wire `ClosureRef` per handler id (span + ADR-0057 excerpt), retained from
     * the most recent frame so a VM fault can be mapped to its `.flux` source
     * offline. Populated in [registerFrameHandlers]; consulted by [vmFaultError].
     */
    internal val handlerRefs = LinkedHashMap<UInt, dev.flux.host.wire.ClosureRef>()

    /**
     * Source-file mappings (file id → path) from the most recent frame, used to
     * resolve a [FluxSpan] to a path for the overlay (Appendix D §D.12.2).
     */
    internal var files: List<FileEntry> = emptyList()

    /**
     * The string resolver threaded into the VM for `STR_LEN`/`STR_CONCAT`. Built
     * from the most recent frame's string table (Appendix D §D.9). When an event
     * or thunk produces a string the table lacks, [internString] grows it through
     * the dev server and updates this resolver in place.
     */
    internal var stringResolver: StringResolver = TableStringResolver(emptyMap())

    /**
     * Internal accessors for the shadow tree's ADR-0027 prop-thunk
     * materialisation: the VM runs a node's thunk against the live signal graph
     * using the same resolver the dispatch path uses, so interpolated strings
     * intern consistently with the graph.
     */
    internal val materializationSignals: SignalGraph get() = signals
    internal val materializationStrings: StringResolver get() = stringResolver

    /**
     * The reverse string index (INV-1 canonicality, T8): maps a resolved
     * `String` back to its canonical wire `StringId` in O(1) for native event
     * dispatch into the VM. Replaces the pre-interning linear scan (ADR-0027 §T8).
     * Strings the table lacks are interned on demand (4d), so this index is never
     * the source of a synthetic id.
     */
    internal var stringIndex: StringInterning = StringInterning.empty()

    /**
     * The shared pending-`Http`-request store (FLUX-047); consulted by the
     * default async resolver so a fetched cell resolves through the network.
     */
    private val httpRequests: HttpRequestStore = HttpRequestStore()

    /** The production `Http` transport (FLUX-047); `HttpOkHttpTransport`. */
    private val httpTransport: HttpTransport = HttpOkHttpTransport()

    /**
     * The async-future resolver for `await` (ADR-0044). Defaults to a resolver
     * that settles parked `Http` cells (cap 14) through the real network using
     * the live string resolver; non-`Http` futures pass through untouched.
     */
    public var asyncResolver: AsyncResolver =
        makeHttpResolver(httpRequests, httpTransport, stringResolver)

    internal val reactiveScope: CoroutineScope = CoroutineScope(SupervisorJob() + reactiveDispatcher.dispatcher) // FLUX-062: internal for the debug glue

    /** Wraps this executor for the adapter kit's [WeakReference] boundary. */
    public fun asKitExecutor(): KitExecutor = this

    /** Connects the transport and begins forwarding frames into the VM. */
    public fun start() {
        transport.connect { bytes -> receiveFrame(bytes) }
    }

    /**
     * Applies a raw frame off the reactive dispatcher, then refreshes views; the
     * intake pipeline lives in `FluxExecutorFrames.kt` (FLUX-088 slice 14).
     */
    @MainThread
    public fun receiveFrame(bytes: ByteArray) {
        receiveFrameBytes(bytes)
    }

    /**
     * Dispatches an adapter [event] into the VM; the stale-row guard, row-context
     * reseed and payload interning live in `FluxExecutorDispatch.kt` (FLUX-088 slice 14).
     */
    @MainThread
    override fun dispatch(event: HandlerEvent) {
        dispatchAdapterEvent(event)
    }

    /**
     * Runs the closure [handlerId] with [payload] in the VM, then reconciles only
     * the dirty subset of the tree (R1 / ADR-0027): the written signal ids drive
     * a `reconcileDirty` walk that touches exactly `dependents[S]`, never the whole
     * tree. All stateful work is confined to [reactiveDispatcher].
     *
     * @param handlerId the closure-table index to run.
     * @param payload the handler argument placed in `r0` (already interned).
     */
    @MainThread
    public fun dispatch(
        handlerId: UInt,
        payload: FluxValue = FluxValue.NullVal,
    ) {
        if (dispatchDebugAware(handlerId, payload)) return // FLUX-062: park when a debugger is attached
        val closure = closureFor(handlerId) ?: return
        val result =
            if (closure.instructions.isNotEmpty()) {
                FluxBytecodeVM.run(
                    closure.instructions,
                    signals,
                    payload,
                    stringResolver,
                    capabilities,
                    permissions,
                )
            } else {
                FluxBytecodeVM.run(
                    closure.bytecode,
                    signals,
                    payload,
                    stringResolver,
                    capabilities,
                    permissions,
                )
            }
        when (result) {
            is VmResult.Success -> {
                val seq = shadowTree.lastSeq()
                val written =
                    result.outcome.signals
                        .map { it.first }
                        .toSet()
                trace(seq) { dev.flux.host.shadow.TraceEvent.Dispatch(seq = seq, handlerId) }
                trace(seq) { dev.flux.host.shadow.TraceEvent.Signals(seq = seq, ids = written.sortedBy { it }) }
                if (written.isNotEmpty()) {
                    shadowTree.reconcileDirty(shadowTree.rootNode?.id ?: 0u, written)
                    // A handler wrote signals, so dependent nodes re-materialised
                    // their props (R1). Notify the render layer so Compose
                    // re-composes and picks up the new values (the shadow tree is
                    // the source of truth; the composable must be told to re-read).
                    onTreeChanged?.invoke()
                } else {
                    trace(seq) { dev.flux.host.shadow.TraceEvent.Dirty(seq = seq, ids = emptyList()) }
                    shadowTree.emitStepEnd()
                }
            }
            is VmResult.Failure ->
                reactiveDispatcher.dispatcher.dispatch(EmptyCoroutineContext) {
                    onError?.invoke(vmFaultError(handlerId, result.kind, result.offset))
                }
        }
    }

    /** The handler-closure table: registered bytecode + decoded instructions. */
    internal val closures = LinkedHashMap<UInt, Closure>()

    /** The node-id-keyed lifecycle hooks (spec task 5, §18.4). */
    internal val lifecycle = LinkedHashMap<UInt, LifecycleHooks>()

    /**
     * The lifecycle closures bound to a node id (spec task 5, §18.4). `onMount`
     * runs when the node is created; `onCleanup` runs when it is removed.
     */
    public data class LifecycleHooks(
        val onMount: ByteArray? = null,
        val onCleanup: ByteArray? = null,
    )

    /** A registered handler closure: bytecode + captured signals. */
    public data class Closure(
        val bytecode: ByteArray,
        /** Decoded once at registration (R3) so dispatch never re-decodes on every tap. */
        val instructions: List<Instruction> = emptyList(),
    )

    /** Tears down the executor and transport. */
    public fun dispose() {
        transport.close()
    }

    /** Tracks the test dispatcher's last frame seq so tests can drive traces. */
    internal fun lastSeq(): UInt = shadowTree.lastSeq()
}
