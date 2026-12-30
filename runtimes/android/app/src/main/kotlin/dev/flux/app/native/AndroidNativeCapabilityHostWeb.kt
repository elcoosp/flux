package dev.flux.app.native

import dev.flux.host.vm.FluxValue
import dev.flux.host.vm.SignalStore
import dev.flux.host.vm.VmError
import dev.flux.host.vm.VmErrorKind.CAPABILITY_DENIED
import dev.flux.host.vm.VmErrorKind.TYPE_MISMATCH
import android.util.Log

/**
 * Cap 12 — WebView (FLUX-048): the real `android.webkit` bodies for the host↔web
 * escape hatch, behind the same [AndroidNativeCapabilityHost] seam as the other
 * concrete capabilities. The live sandboxed webviews are mounted by the Compose
 * renderer (`RenderWebHost`) and registered in [WebHostViews]; these bodies
 * resolve the call against the primary handle.
 *
 * All bodies stay on the reactive dispatcher's calling convention: `load` and
 * `sendMessage` issue the framework call synchronously (fire-and-forget, like
 * DeepLink.open), and `evaluate` marks the cell Pending, resolving it from the
 * `evaluateJavascript` callback (ADR-0044 result-cell pattern). A call with no
 * live webview — or no wired [AndroidNativeCapabilityHost.argTextResolver] —
 * degrades to a typed [VmError] (CAPABILITY_DENIED), never a crash (ADR-0057).
 */

/** Reads the string text of the first record field, via the wired resolver. */
private fun AndroidNativeCapabilityHost.argText(args: FluxValue): String? {
    val resolver = argTextResolver ?: return null
    val rec = args as? FluxValue.RecordVal ?: return null
    val v = rec.fields.firstOrNull()?.value as? FluxValue.StrVal ?: return null
    return resolver(v.id)
}

/** WebView method dispatch: `load` (1) / `evaluate` (2) / `sendMessage` (3). */
internal fun AndroidNativeCapabilityHost.web(
    methodId: UShort,
    args: FluxValue,
    signals: SignalStore,
    cellId: UInt,
) {
    val handle = WebHostViews.primary()
    val text = argText(args)
    when (methodId) {
        1u.toUShort() -> {
            // WebView.load(src): navigate the live sandboxed webview. An http(s)
            // URL loads remotely; any other text loads as html (the src contract).
            if (handle == null || text == null) throw VmError(CAPABILITY_DENIED, 12u)
            handle.load(text)
            signals.write(cellId, args)
        }
        2u.toUShort() -> {
            // WebView.evaluate(script): run JS in the page; the result cell
            // stays Pending until the callback delivers the JS result string.
            if (handle == null || text == null) throw VmError(CAPABILITY_DENIED, 12u)
            signals.markPending(cellId)
            handle.evaluateJs(text) { result ->
                signals.resolveCell(cellId, if (result == null) FluxValue.NullVal else FluxValue.StrVal(resolver.intern(result)))
            }
        }
        3u.toUShort() -> {
            // WebView.sendMessage(message): post to the host↔web bridge (the
            // page's window.fluxOnHostMessage hook). Fire-and-forget.
            if (handle == null || text == null) throw VmError(CAPABILITY_DENIED, 12u)
            handle.postMessageToPage(text)
            signals.write(cellId, FluxValue.BoolVal(true))
        }
        else -> {
            Log.w("FluxWeb", "unknown WebView method $methodId — denying")
            throw VmError(TYPE_MISMATCH, 0u)
        }
    }
}
