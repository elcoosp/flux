package dev.flux.app

import android.graphics.BitmapFactory
import android.os.Handler
import android.os.Looper
import android.webkit.WebView
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.material3.Button
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.Modifier
import androidx.compose.ui.viewinterop.AndroidView
import dev.flux.app.native.AndroidWebHostHandle
import dev.flux.app.native.FluxWebJsBridge
import dev.flux.app.native.WebHostViews
import dev.flux.host.media.ImageCache
import dev.flux.host.shadow.ShadowNode
import dev.flux.ui.PropsIndex

/**
 * Leaf primitives of the shadow-tree renderer (FLUX-088 slice 39): `Text`,
 * `Button`, `TextInput` and `Image`, each reading its resolved props through
 * [ShadowNode.observeProps]. The dispatch facade lives in [FluxTreeView]
 * (`ShadowTreeRenderer.kt`); the layout containers live in
 * `ShadowTreeRendererLayout.kt` and the navigation / overlay containers in
 * `ShadowTreeRendererNav.kt`.
 */

/** A [Text] leaf from the node's `text` prop. */
@Composable
internal fun RenderText(node: ShadowNode) {
    val props = node.observeProps()
    val text = props.getString(PropsIndex.TEXT_TEXT).orEmpty()
    Text(
        text = text,
        modifier = Modifier.padding(4.dp),
    )
}

/** A [Button] whose label comes from `text` and whose tap fires `onPress`. */
@Composable
internal fun RenderButton(
    node: ShadowNode,
    onButtonClick: (UInt, UInt) -> Unit,
) {
    val props = node.observeProps()
    val label = props.getString(PropsIndex.BUTTON_TEXT).orEmpty()
    val handlerId = props.getHandler(PropsIndex.BUTTON_ON_PRESS)
    Button(onClick = { onButtonClick(handlerId, node.id) }) {
        Text(label)
    }
}

/**
 * A native [androidx.compose.material3.TextField] leaf driven by the node's
 * `text` / `placeholder` props.
 *
 * Editing the field dispatches the node's `onChangeText` handler with the new
 * value as the [dev.flux.host.wire.HandlerEvent.payload] (the compiler binds that payload to the
 * handler's first parameter, FLUX-014), so a Flux `TextInput` is fully
 * interactive: typed characters flow into a state signal and back out as the
 * controlled `text` prop. A null/invalid handler id is a no-op.
 */
@Composable
internal fun RenderTextInput(
    node: ShadowNode,
    onTextChange: (UInt, UInt, String) -> Unit,
    modifier: Modifier = Modifier,
) {
    val props = node.observeProps()
    val propsText = props.getString(PropsIndex.TEXT_INPUT_TEXT).orEmpty()
    val placeholder = props.getString(PropsIndex.TEXT_INPUT_PLACEHOLDER).orEmpty()
    val handlerId = props.getHandler(PropsIndex.TEXT_INPUT_ON_CHANGE_TEXT)
    // The field is a controlled TextField whose displayed value is held in a local
    // MutableState so keystrokes appear instantly. Routing every keystroke through
    // the executor → VM → signal → reconcile round-trip and reading `value` straight
    // from the shadow prop would snap the field back to the stale snapshot on the
    // next recomposition and drop characters (FLUX-014: the compiler binds the
    // payload to the handler's first parameter). We seed the local state from the
    // prop once, then re-sync it only when the *external* prop actually changes
    // (e.g. the Add-task handler clears `newTask`), so in-flight typed edits are
    // never overwritten by the round-trip. `modifier` carries the row weight so the
    // field shares the row with its sibling button instead of filling the width.
    var textState by remember { mutableStateOf(propsText) }
    LaunchedEffect(propsText) {
        if (propsText != textState) textState = propsText
    }
    val focusRequester = remember { FocusRequester() }
    LaunchedEffect(Unit) { focusRequester.requestFocus() }
    androidx.compose.material3.TextField(
        value = textState,
        onValueChange = {
            textState = it
            onTextChange(handlerId, node.id, it)
        },
        placeholder = { Text(placeholder) },
        modifier = modifier.fillMaxWidth().padding(4.dp).focusRequester(focusRequester),
    )
}

/**
 * Renders an `Image` leaf (FLUX-039): fetches the `source` prop over HTTP from
 * the dev server's asset route, caches the decoded bitmap in the shared
 * [imageCache] (LRU memory + single-flight fetch), and shows a grey placeholder
 * until the bitmap arrives or if loading fails (BR-003 — never crash the host).
 *
 * Reads `width` / `height` / `resizeMode` props; absent dimensions let the image
 * fill its parent. The load runs off the main thread (the cache's async fetcher)
 * and is keyed by the resolved URL, so a repeated `Image` with the same `source`
 * is served from cache without a second network round-trip.
 */
@Composable
internal fun RenderImage(
    node: ShadowNode,
    imageCache: ImageCache,
    assetBaseUrl: String,
) {
    val props = node.observeProps()
    val src = props.getString(PropsIndex.IMAGE_SOURCE).orEmpty()
    val width = props.getFloat(PropsIndex.IMAGE_WIDTH)?.let { Dp(it.toFloat()) }
    val height = props.getFloat(PropsIndex.IMAGE_HEIGHT)?.let { Dp(it.toFloat()) }
    val resizeMode =
        when (props.getString(PropsIndex.IMAGE_RESIZE_MODE)) {
            "fit" -> ContentScale.Fit
            "stretch" -> ContentScale.FillBounds
            else -> ContentScale.Crop
        }

    // Placeholder shown until the bitmap arrives or on load failure.
    var bitmap by remember(node) { mutableStateOf<androidx.compose.ui.graphics.ImageBitmap?>(null) }
    var failed by remember(node) { mutableStateOf(false) }

    LaunchedEffect(src, assetBaseUrl) {
        if (src.isEmpty()) {
            bitmap = null
            failed = false
            return@LaunchedEffect
        }
        failed = false
        bitmap = null
        val url = imageCache.resolveUrl(src, assetBaseUrl)
        when (val result = imageCache.get(url)) {
            is ImageCache.Result.Success -> {
                val decoded =
                    BitmapFactory.decodeByteArray(
                        result.bytes,
                        0,
                        result.bytes.size,
                    )
                bitmap = decoded?.asImageBitmap()
                failed = decoded == null
            }
            is ImageCache.Result.Failure -> failed = true
        }
    }

    val modifier =
        Modifier
            .then(width?.let { Modifier.width(it) } ?: Modifier)
            .then(height?.let { Modifier.height(it) } ?: Modifier.fillMaxWidth())
            .then(if (width == null && height == null) Modifier.fillMaxWidth() else Modifier)

    // Local snapshot of the delegated state so the null check below smart-casts
    // (BR-003: never crash the host — a `!!` here would race a concurrent
    // placeholder reset into a KotlinNullPointerException).
    val shownBitmap = bitmap
    if (shownBitmap != null) {
        Image(
            bitmap = shownBitmap,
            contentDescription = null,
            contentScale = resizeMode,
            modifier = modifier,
        )
    } else {
        // Placeholder box — grey while loading, red tint on failure (BR-003).
        Canvas(modifier = modifier) {
            drawRect(
                color =
                    if (failed) {
                        Color(0xFFFF6B6B)
                    } else {
                        Color(0xFF2A2A2E)
                    },
            )
        }
    }
}

// ── FLUX-048: the WebView escape hatch ───────────────────────────────────────

/** Loads [src] into [webView] — an http(s) URL remotely, other text as html. */
private fun loadWebHostSrc(
    webView: WebView,
    src: String,
) {
    val isUrl = src.startsWith("http://") || src.startsWith("https://")
    if (isUrl) {
        webView.loadUrl(src)
    } else {
        webView.loadData(src, "text/html", "UTF-8")
    }
}

/**
 * Renders a `WebHost` leaf (FLUX-048): a sandboxed [android.webkit.WebView]
 * mounted through the platform's own [AndroidView] wrapper (AGENTS.md §0.2 —
 * the sanctioned interop path for framework views). The node's `src` prop feeds
 * the navigation, and the page posts host-bound messages through
 * `window.fluxHost.postMessage` — dispatched onto the node's bound `onMessage`
 * handler via the [onWebMessage] callback. The live webview registers with
 * [WebHostViews] so the WebView capability ops (`load`/`evaluate`/`sendMessage`)
 * reach it from the injected native-capability seam.
 */
@Composable
internal fun RenderWebHost(
    node: ShadowNode,
    onWebMessage: (UInt, UInt, String) -> Unit,
) {
    val props = node.observeProps()
    val src = props.getString(PropsIndex.WEBVIEW_SRC).orEmpty()
    val handlerId = props.getHandler(PropsIndex.WEBVIEW_ON_MESSAGE)
    val mainHandler = remember { Handler(Looper.getMainLooper()) }
    val jsBridge = remember(node.id, handlerId) {
        FluxWebJsBridge(node.id, handlerId) { nodeId, msgHandlerId, message ->
            // §3.7: the @JavascriptInterface callback runs on the WebView's
            // "JavaBridge" thread; hop to the reactive (main) dispatcher before
            // touching the executor.
            mainHandler.post { onWebMessage(nodeId, msgHandlerId, message) }
        }
    }
    // The live webview, captured by the factory so the effect below can
    // register the bridge handle once the view exists.
    var webView by remember { mutableStateOf<WebView?>(null) }
    AndroidView(
        factory = { context ->
            WebView(context).apply {
                settings.javaScriptEnabled = true
                settings.domStorageEnabled = true
                settings.allowFileAccess = false
                addJavascriptInterface(jsBridge, "fluxHost")
                webView = this
            }
        },
        update = { view ->
            // Keep the JS interface current across hot swaps; the page-side
            // object refreshes on the next navigation.
            view.addJavascriptInterface(jsBridge, "fluxHost")
            loadWebHostSrc(view, src)
        },
        onRelease = { view -> view.destroy() },
    )
    DisposableEffect(webView, node.id) {
        val live = webView
        if (live != null) WebHostViews.register(node.id, AndroidWebHostHandle(live))
        onDispose { WebHostViews.unregister(node.id) }
    }
}
