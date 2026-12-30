package dev.flux.app.native

import android.webkit.JavascriptInterface
import android.webkit.WebView
import java.util.concurrent.ConcurrentHashMap
import org.json.JSONObject

/**
 * The live `WebHost` webviews of the app shell (FLUX-048).
 *
 * The `WebView` capability ops (`load` (12,1) / `evaluate` (12,2) /
 * `sendMessage` (12,3)) need the LIVE web content view, which the Compose
 * renderer owns (`RenderWebHost` mounts a sandboxed `android.webkit.WebView`
 * through the platform's own `AndroidView` wrapper, AGENTS.md §0.2), while the
 * capability registry lives in the injected
 * [dev.flux.host.vm.AndroidNativeCapabilityHost]. [WebHostViews] is the seam
 * between them: every mounted `WebHost` registers its handle here under its
 * node id (and becomes the "primary" web content), and the capability bodies
 * resolve calls against the primary handle.
 *
 * There is exactly one live web-content surface per app process, and a
 * capability call carries no node target, so ops act on the most recently
 * mounted `WebHost` — a project with several `WebHost` nodes drives the
 * latest one imperatively. With none mounted the ops degrade to a typed
 * `VmError` (CAPABILITY_DENIED), never a crash (ADR-0057).
 *
 * Bridge contract (page side, both hosts):
 * - web → host: the page posts `window.fluxHost.postMessage(<string>)`
 *   (Android `@JavascriptInterface`) / `window.webkit.messageHandlers.fluxHost
 *   .postMessage(<string>)` (iOS); the host dispatches the node's bound
 *   `onMessage` handler with the message as the payload.
 * - host → web: the host evaluates `window.fluxOnHostMessage(<json-string>)` —
 *   a hook the page defines when it wants to receive host messages.
 */
internal interface WebHostHandle {
    /** Navigates to [src] — an http(s) URL loads remotely; other text loads as html. */
    fun load(src: String)

    /** Runs [script] in the page; [onResult] receives the JS result or null. */
    fun evaluateJs(
        script: String,
        onResult: (String?) -> Unit,
    )

    /** Delivers [message] to the page's `window.fluxOnHostMessage` hook. */
    fun postMessageToPage(message: String)
}

/** The real `android.webkit` glue for one mounted `WebHost` node. */
internal class AndroidWebHostHandle(
    private val webView: WebView,
) : WebHostHandle {
    override fun load(src: String) {
        val isUrl = src.startsWith("http://") || src.startsWith("https://")
        if (isUrl) {
            webView.loadUrl(src)
        } else {
            webView.loadData(src, "text/html", "UTF-8")
        }
    }

    override fun evaluateJs(
        script: String,
        onResult: (String?) -> Unit,
    ) {
        // The result arrives as a JSON-encoded literal (a quoted string, or the
        // bare text `null`); unwrap the quotes so callers see the real text.
        webView.evaluateJavascript(script) { result ->
            val text =
                when {
                    result == null || result == "null" -> null
                    else -> result.removeSurrounding("\"")
                }
            onResult(text)
        }
    }

    override fun postMessageToPage(message: String) {
        // JSON-quote the payload so however hostile the message, it lands as a
        // single safe JS string literal.
        val literal = JSONObject.quote(message)
        webView.evaluateJavascript(
            "window.fluxOnHostMessage && window.fluxOnHostMessage($literal)",
            null,
        )
    }
}

/**
 * The `@JavascriptInterface` object the page reaches as `window.fluxHost`.
 * Pure-JVM (no framework calls in the dispatch path) so the bridge-callback
 * contract is unit-testable on the plain JVM (AGENTS.md §1.1).
 *
 * The node/handler identity is captured at mount; the closure table hot-swap
 * keeps the handler id stable per node prop, so a rebind is not needed.
 *
 * @property nodeId the mounted `WebHost` node (stamps the dispatched event).
 * @property handlerId the node's bound `onMessage` handler.
 * @property onWebMessage the renderer's dispatch callback (executor dispatch).
 */
internal class FluxWebJsBridge(
    private val nodeId: UInt,
    private val handlerId: UInt,
    private val onWebMessage: (nodeId: UInt, handlerId: UInt, message: String) -> Unit,
) {
    /** The page posts a host-bound message: `window.fluxHost.postMessage(s)`. */
    @JavascriptInterface
    fun postMessage(message: String) {
        onWebMessage(nodeId, handlerId, message)
    }
}

/** The node-keyed registry of live `WebHost` handles (see [WebHostHandle]). */
internal object WebHostViews {
    private val handles = ConcurrentHashMap<UInt, WebHostHandle>()

    @Volatile
    private var lastNodeId: UInt? = null

    /** Registers [handle] under [nodeId] and marks it the primary web content. */
    fun register(
        nodeId: UInt,
        handle: WebHostHandle,
    ) {
        handles[nodeId] = handle
        lastNodeId = nodeId
    }

    /** Drops the registration for [nodeId] (called when the node unmounts). */
    fun unregister(nodeId: UInt) {
        handles.remove(nodeId)
        if (lastNodeId == nodeId) lastNodeId = null
    }

    /** The live web content the capability ops act on, or null when none. */
    fun primary(): WebHostHandle? = lastNodeId?.let { handles[it] }
}
