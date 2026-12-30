package dev.flux.host

import dev.flux.host.vm.TableStringResolver
import dev.flux.host.wire.STRING_ID_CANONICAL_CEILING
import dev.flux.host.wire.assertCanonicalStringId
import dev.flux.host.wire.internStringFrameBytes
import dev.flux.host.wire.stringInternedId
import kotlinx.coroutines.CompletableDeferred

/**
 * Dynamic string interning for [FluxExecutor] (FLUX-088 slice 14): the state root
 * stays in `FluxExecutor.kt`; this module owns the brittleness-4d contract —
 * strings the wire string table did not carry are interned by a suspendable RPC
 * against the dev server, and the canonical id (always
 * `< STRING_ID_CANONICAL_CEILING`) is cached in the executor's reverse index and
 * the VM's string resolver.
 */

/**
 * Non-suspending variant: interns [text] locally without a server roundtrip.
 *
 * The returned id is always `< STRING_ID_CANONICAL_CEILING`, so it is safe to
 * place on the wire and into the VM. When the source table already knows [text]
 * its canonical id is returned unchanged; otherwise the deterministic high-half
 * fallback id is minted and cached (the documented dev-only last resort, used
 * only when a server roundtrip cannot be made synchronously).
 *
 * @param text the string to intern.
 * @return the canonical `StringId` for [text].
 */
internal fun FluxExecutor.internStringSync(text: String): UInt {
    val known = stringIndex.resolve(text)
    if (known < STRING_ID_CANONICAL_CEILING) return known
    val id = fallbackId(text)
    stringIndex = stringIndex.with(text, id)
    stringResolver = (stringResolver as? TableStringResolver)?.with(text, id)
        ?: TableStringResolver(mapOf(id to text))
    return id
}

/**
 * Suspends, sending [text] to the dev server for interning, and returns the
 * server-assigned canonical id (brittleness 4d).
 *
 * The returned id is always `< STRING_ID_CANONICAL_CEILING`, so it is safe to
 * place on the wire and into the VM. The reply is inferred from the source
 * table: if [text] is already in the reverse index the canonical id is returned
 * without a round trip. On any malformed or missing reply the [text] is
 * interned under a deterministic id biased into the high half (the only
 * remaining local fallback, used only when the transport cannot reach the
 * server) and surfaced as a non-fatal error so the host keeps running.
 *
 * @param text the string to intern.
 * @return the canonical `StringId` for [text].
 */
public suspend fun FluxExecutor.internString(text: String): UInt {
    val known = stringIndex.resolve(text)
    if (known < STRING_ID_CANONICAL_CEILING) return known
    val reply =
        try {
            suspendIntern(text)
        } catch (e: Exception) {
            onError?.invoke(FluxError(kind = FluxErrorKind.RUNTIME, message = "intern: ${e.message}"))
            null
        }
    val id = reply ?: fallbackId(text)
    // The server-assigned id is canonical by contract; a >=ceiling reply would
    // be a synthetic fallback the wire path must never emit (FLUX-084). The
    // local `fallbackId` below is the documented dev-only last resort and is
    // deliberately excluded from this check.
    if (reply != null) assertCanonicalStringId(reply)
    // Promote the freshly interned string into the local reverse index so a
    // later dispatch of the same text stays O(1) and canonical.
    stringIndex = stringIndex.with(text, id)
    stringResolver = (stringResolver as? TableStringResolver)?.with(text, id)
        ?: TableStringResolver(mapOf(id to text))
    return id
}

/** Suspends until the dev server replies to the `InternString` request. */
private suspend fun FluxExecutor.suspendIntern(text: String): UInt? {
    val pending = CompletableDeferred<UInt?>()
    val listener: (ByteArray) -> Unit = { bytes -> pending.complete(stringInternedId(bytes)) }
    transport.addFrameListener(listener)
    try {
        transport.send(internStringFrameBytes(text))
        return pending.await()
    } finally {
        transport.removeFrameListener(listener)
    }
}

/**
 * Resolves an interned [id] back to its text via the live frame table — the
 * inverse of the interning contract above (§3.8). The platform shells'
 * capability bodies (e.g. the FLUX-048 WebView bridge) use it to recover the
 * string a handler passed to a capability call, because `CALL_CAP` arguments
 * carry ids, not text. An unbound id degrades to the resolver's decimal
 * fallback (the `StringResolver` contract — the caller's degrade path, e.g. a
 * webview loading garbage as html in the sandbox, stays bounded and visible).
 */
public fun FluxExecutor.resolveCapabilityArgText(id: UInt): String = stringResolver.resolve(id)

/** Deterministic local fallback id (high half) used only when the server is unreachable. */
private fun FluxExecutor.fallbackId(text: String): UInt {
    var h: UInt = 0x811c9dc5u
    for (b in text.toByteArray(Charsets.UTF_8)) {
        h = (h xor b.toUInt()) * 0x1000193u
    }
    return STRING_ID_CANONICAL_CEILING or (h and 0x7FFF_FFFFu)
}
