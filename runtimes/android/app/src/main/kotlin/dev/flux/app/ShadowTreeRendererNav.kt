package dev.flux.app

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import dev.flux.host.media.ImageCache
import dev.flux.host.shadow.ShadowNode

/**
 * Navigation and overlay containers of the shadow-tree renderer (FLUX-088
 * slice 39): the `Router` screen-swap composable, the generic fallback
 * container, and the FLUX-038 overlay containers (`Modal` / `Sheet` / `Dialog`)
 * plus the FLUX-042 `Animate` wrapper in their degraded (pre-ADR-0048) form —
 * the content / animated subtree is hosted inside a plain container so the app
 * renders rather than blanking. The native presentation / animation is gated
 * on ADR-0048; the dev/release parity mapping is already pinned by
 * `flux-parity`.
 *
 * The dispatch facade lives in [FluxTreeView] (`ShadowTreeRenderer.kt`); the
 * layout containers live in `ShadowTreeRendererLayout.kt` and the leaf
 * primitives in `ShadowTreeRendererLeaves.kt`.
 */

/**
 * Renders the active `Screen` of a `Router` node. Reads [routerVersion] (a value
 * that changes on every applied frame / dispatch) so Compose re-runs this
 * composable when `RouterNav.navigate` changes signal 97 and the host picks a
 * different active child — without it the router node's props stay equal and the
 * screen would never swap (the reported "navigation does nothing" bug).
 */
@Composable
internal fun RenderRouter(
    node: ShadowNode,
    onButtonClick: (UInt, UInt) -> Unit,
    routerVersion: Int,
    onTextChange: (UInt, UInt, String) -> Unit = { _, _, _ -> },
    onWebMessage: (UInt, UInt, String) -> Unit = { _, _, _ -> },
    imageCache: ImageCache,
    assetBaseUrl: String = "http://localhost:7332/assets/",
) {
    // `routerVersion` is read by the caller's recomposition: when it changes
    // (every applied frame / dispatch) FluxRoot re-runs and re-invokes this with
    // a new value, so the active child is re-resolved. We forward it down so any
    // nested router also swaps.
    val child = activeChildrenProvider?.invoke(node)
    if (child != null) {
        FluxTreeView(
            child,
            onButtonClick,
            routerVersion,
            onTextChange,
            onWebMessage,
            imageCache = imageCache,
            assetBaseUrl = assetBaseUrl,
        )
    }
}

/** Generic container: lays its children out in a vertical column. */
@Composable
internal fun RenderContainer(
    node: ShadowNode,
    onButtonClick: (UInt, UInt) -> Unit,
    routerVersion: Int,
    onTextChange: (UInt, UInt, String) -> Unit = { _, _, _ -> },
    onWebMessage: (UInt, UInt, String) -> Unit = { _, _, _ -> },
    imageCache: ImageCache,
    assetBaseUrl: String = "http://localhost:7332/assets/",
) {
    Column(modifier = Modifier.fillMaxWidth()) {
        for (child in node.children) {
            FluxTreeView(
                child,
                onButtonClick,
                routerVersion,
                onTextChange,
                onWebMessage,
                imageCache = imageCache,
                assetBaseUrl = assetBaseUrl,
            )
        }
    }
}

/** The degraded overlay form shared by `Modal` / `Sheet` / `Dialog` / `Animate`. */
@Composable
internal fun RenderOverlayContainer(
    node: ShadowNode,
    onButtonClick: (UInt, UInt) -> Unit,
    routerVersion: Int,
    onTextChange: (UInt, UInt, String) -> Unit = { _, _, _ -> },
    onWebMessage: (UInt, UInt, String) -> Unit = { _, _, _ -> },
    imageCache: ImageCache,
    assetBaseUrl: String = "http://localhost:7332/assets/",
) {
    Column(modifier = Modifier.fillMaxWidth()) {
        for (child in node.children) {
            FluxTreeView(
                child,
                onButtonClick,
                routerVersion,
                onTextChange,
                onWebMessage,
                imageCache = imageCache,
                assetBaseUrl = assetBaseUrl,
            )
        }
    }
}
