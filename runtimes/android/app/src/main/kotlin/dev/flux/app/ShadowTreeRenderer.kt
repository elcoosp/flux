package dev.flux.app

import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import dev.flux.host.media.ImageCache
import dev.flux.host.shadow.ShadowNode
import dev.flux.ui.PropsIndex

/**
 * Renders the reconciled [ShadowNode] tree as real Compose UI (FA-RENDER Phase
 * A). The dev adapters emit an in-memory `FluxNativeView` (FLUX-009); this
 * host walks the *shadow tree* — whose `props` already carry resolved
 * [dev.flux.ui.FluxValue]s — and materializes the equivalent Compose subtree so the counter
 * example shows genuine native views instead of the MLP placeholder.
 *
 * The renderer is a pure projection of the tree: the shadow tree stays the
 * source of truth and is mutated in place (same node instances, new `props`),
 * so Compose must be told when a node's props change. That signal comes from
 * the node's [ShadowNode.propsState] observable, which the app supplies as a
 * Compose `MutableState`. Reading [observeProps] inside a leaf composable makes
 * Compose re-run that leaf whenever the executor re-materialises its props
 * (e.g. after a tap increments `count`) — mirroring SwiftUI, which observes the
 * tree mutation directly. No manual recomposition counter is threaded through
 * the render functions.
 *
 * Button clicks are forwarded through [onButtonClick] (the executor's
 * `dispatch`), which is confined to the reactive dispatcher by the caller.
 *
 * Split into single-responsibility modules (FLUX-088 slice 39): this file is
 * the dispatch facade — the node-kind → composable table, the shared
 * router/provider seam and the two helpers every renderer module uses. The
 * per-responsibility composable families live in
 * `ShadowTreeRenderer{Layout,Leaves,Nav}.kt`.
 *
 * @param node the root node to render.
 * @param onButtonClick invoked with a button's bound handler id on tap.
 */
@Composable
public fun FluxTreeView(
    node: ShadowNode?,
    onButtonClick: (handlerId: UInt, nodeId: UInt) -> Unit,
    /** Bumped on every applied frame / dispatch so routers re-read the active
     * route (signal 97) and swap the visible screen even though a router node's
     * own props do not change on navigation. */
    routerVersion: Int = 0,
    /** Fired with a text-input's `onChangeText` handler id and the new value. */
    onTextChange: (UInt, UInt, String) -> Unit = { _, _, _ -> },
    /** Fired with a `WebHost` node's `onMessage` handler id, the node id, and
     * the message the page posted to the host↔web bridge (FLUX-048). */
    onWebMessage: (UInt, UInt, String) -> Unit = { _, _, _ -> },
    /** Layout weight applied to this node by a parent [Row] (so a [TextInput]
     * shares the row with its sibling button instead of filling the whole
     * width). Defaults to none. */
    childModifier: Modifier = Modifier,
    /** Shared host-side image cache (FLUX-039): LRU memory + single-flight
     * fetch, keyed by resolved asset/remote URL. */
    imageCache: ImageCache,
    /** Dev-server asset base used to resolve an `Image` `source` prop. */
    assetBaseUrl: String = "http://localhost:7332/assets/",
) {
    if (node == null) return
    when (node.kind) {
        "column" -> RenderColumn(node, onButtonClick, routerVersion, onTextChange, onWebMessage, imageCache, assetBaseUrl)
        "row" -> RenderRow(node, onButtonClick, routerVersion, onTextChange, onWebMessage, imageCache, assetBaseUrl)
        "stack" -> RenderStack(node, onButtonClick, routerVersion, onTextChange, onWebMessage, imageCache, assetBaseUrl)
        "grid" -> RenderGrid(node, onButtonClick, routerVersion, onTextChange, onWebMessage, imageCache, assetBaseUrl)
        "spacer" -> RenderSpacer(node)
        "safearea" -> RenderSafeArea(node, onButtonClick, routerVersion, onTextChange, onWebMessage, imageCache, assetBaseUrl)
        "scrollview" -> RenderScrollView(node, onButtonClick, routerVersion, onTextChange, onWebMessage, imageCache, assetBaseUrl)
        "modal" -> RenderOverlayContainer(node, onButtonClick, routerVersion, onTextChange, onWebMessage, imageCache, assetBaseUrl)
        "sheet" -> RenderOverlayContainer(node, onButtonClick, routerVersion, onTextChange, onWebMessage, imageCache, assetBaseUrl)
        "dialog" -> RenderOverlayContainer(node, onButtonClick, routerVersion, onTextChange, onWebMessage, imageCache, assetBaseUrl)
        "animate" -> RenderOverlayContainer(node, onButtonClick, routerVersion, onTextChange, onWebMessage, imageCache, assetBaseUrl)
        "text" -> RenderText(node)
        "button" -> RenderButton(node, onButtonClick)
        "textinput" -> RenderTextInput(node, onTextChange, childModifier)
        "image" -> RenderImage(node, imageCache, assetBaseUrl)
        // FLUX-048: the WebView escape hatch — a sandboxed android.webkit.WebView
        // mounted through the platform's own AndroidView wrapper (§0.2), fed by
        // the node's `src` prop and the host↔web message bridge.
        "webhost" -> RenderWebHost(node, onWebMessage)
        // A router shows exactly one screen — the one whose `route` prop matches
        // the active navigation signal (ADR-0045). Every other screen is hidden,
        // so tapping "Go to Settings" actually swaps the visible view instead of
        // stacking all screens in a column.
        "router" -> RenderRouter(node, onButtonClick, routerVersion, onTextChange, onWebMessage, imageCache, assetBaseUrl)
        // A screen renders the content it wraps (its own children).
        "screen" -> RenderContainer(node, onButtonClick, routerVersion, onTextChange, onWebMessage, imageCache, assetBaseUrl)
        // TextField/Image have no live adapter subtree in the MLP host; surface
        // a contained placeholder so the tree stays visible.
        else -> RenderContainer(node, onButtonClick, routerVersion, onTextChange, onWebMessage, imageCache, assetBaseUrl)
    }
}

/**
 * Supplies the visible child of a router node from the host shadow tree. Injected
 * by [dev.flux.app.FluxRoot] so the renderer can ask the tree (which owns the
 * signal graph and the active-route query) without depending on the host module.
 * When unset, the router falls back to showing all children.
 */
public var activeChildrenProvider: ((ShadowNode) -> ShadowNode?)? = null

/** Reads [ShadowNode.props] through its observable [State][androidx.compose.runtime.State]. */
@Composable
internal fun ShadowNode.observeProps(): dev.flux.ui.Props = propsState.value

/** Reads the `gap` spacing prop of a linear container, defaulting to 0dp. */
internal fun gapOf(node: ShadowNode): androidx.compose.ui.unit.Dp {
    val gap = node.props.getFloat(PropsIndex.STACK_GAP) ?: 0.0
    return gap.dp
}
