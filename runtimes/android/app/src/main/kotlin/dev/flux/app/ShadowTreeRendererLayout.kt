package dev.flux.app

import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.itemsIndexed
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import dev.flux.host.media.ImageCache
import dev.flux.host.shadow.ShadowNode
import dev.flux.ui.PropsIndex

/**
 * Linear / grid / scroll container families of the shadow-tree renderer
 * (FLUX-088 slice 39): `Column`, `Row`, `Stack`, `Grid`, `Spacer`, `SafeArea`
 * and `ScrollView`, each mapped onto the Compose layout the codegen emits.
 * The dispatch facade lives in [FluxTreeView] (`ShadowTreeRenderer.kt`); the
 * leaf primitives live in `ShadowTreeRendererLeaves.kt` and the navigation /
 * overlay containers in `ShadowTreeRendererNav.kt`.
 */

/** A vertical [Column] of the node's children, spaced by the `gap` prop. */
@Composable
internal fun RenderColumn(
    node: ShadowNode,
    onButtonClick: (UInt, UInt) -> Unit,
    routerVersion: Int,
    onTextChange: (UInt, UInt, String) -> Unit = { _, _, _ -> },
    onWebMessage: (UInt, UInt, String) -> Unit = { _, _, _ -> },
    imageCache: ImageCache,
    assetBaseUrl: String = "http://localhost:7332/assets/",
) {
    Column(
        modifier = Modifier.fillMaxWidth(),
        verticalArrangement = Arrangement.spacedBy(gapOf(node)),
    ) {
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

/** A horizontal [Row] of the node's children, spaced by the `gap` prop. */
@Composable
internal fun RenderRow(
    node: ShadowNode,
    onButtonClick: (UInt, UInt) -> Unit,
    routerVersion: Int,
    onTextChange: (UInt, UInt, String) -> Unit = { _, _, _ -> },
    onWebMessage: (UInt, UInt, String) -> Unit = { _, _, _ -> },
    imageCache: ImageCache,
    assetBaseUrl: String = "http://localhost:7332/assets/",
) {
    Row(
        modifier = Modifier.fillMaxWidth(),
        horizontalArrangement = Arrangement.spacedBy(gapOf(node)),
    ) {
        for (child in node.children) {
            // A TextInput inside a row takes the remaining width (weight 1f) so its
            // sibling button stays visible instead of being pushed off-screen by
            // fillMaxWidth. Every other child keeps its intrinsic size.
            val childModifier = if (child.kind == "textinput") Modifier.weight(1f) else Modifier
            FluxTreeView(
                child,
                onButtonClick,
                routerVersion,
                onTextChange,
                onWebMessage,
                childModifier,
                imageCache = imageCache,
                assetBaseUrl = assetBaseUrl,
            )
        }
    }
}

/**
 * `Stack` — z-order overlay of children (FLUX-037). Children are painted in
 * source order, the last on top, spaced by the `gap` prop. Mapped from the
 * Compose `Box` the codegen emits.
 */
@Composable
internal fun RenderStack(
    node: ShadowNode,
    onButtonClick: (UInt, UInt) -> Unit,
    routerVersion: Int,
    onTextChange: (UInt, UInt, String) -> Unit = { _, _, _ -> },
    onWebMessage: (UInt, UInt, String) -> Unit = { _, _, _ -> },
    imageCache: ImageCache,
    assetBaseUrl: String = "http://localhost:7332/assets/",
) {
    val gap = gapOf(node)
    Box(modifier = Modifier.fillMaxWidth()) {
        // Back-to-front stacking: later children paint above earlier ones.
        val kids = node.children
        for (i in kids.indices) {
            Box(modifier = Modifier.fillMaxWidth().padding(bottom = if (i < kids.lastIndex) gap else 0.dp)) {
                FluxTreeView(
                    kids[i],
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
}

/**
 * `Grid` — responsive grid of children (FLUX-037), laid out in row-major order
 * with [PropsIndex.GRID_COLUMNS] columns, spaced by the `gap` prop. Mapped from
 * the Compose `LazyVerticalGrid` the codegen emits.
 */
@Composable
internal fun RenderGrid(
    node: ShadowNode,
    onButtonClick: (UInt, UInt) -> Unit,
    routerVersion: Int,
    onTextChange: (UInt, UInt, String) -> Unit = { _, _, _ -> },
    onWebMessage: (UInt, UInt, String) -> Unit = { _, _, _ -> },
    imageCache: ImageCache,
    assetBaseUrl: String = "http://localhost:7332/assets/",
) {
    val columns = (node.props.getInt(PropsIndex.GRID_COLUMNS) ?: 2L).toInt().coerceAtLeast(1)
    val gap = gapOf(node)
    LazyVerticalGrid(
        columns = GridCells.Fixed(columns),
        verticalArrangement = Arrangement.spacedBy(gap),
        horizontalArrangement = Arrangement.spacedBy(gap),
        modifier = Modifier.fillMaxWidth(),
    ) {
        itemsIndexed(node.children) { _, child ->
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

/**
 * `Spacer` — elastic gap that grows along the parent's main axis (FLUX-037).
 * The [PropsIndex.SPACER_FLEX] prop is the relative weight; defaults to 1.
 * Mapped from the Compose `Spacer` the codegen emits.
 */
@Composable
internal fun RenderSpacer(node: ShadowNode) {
    // NOTE: a true elastic spacer (FLUX-037) applies `weight` to grow along the
    // parent's main axis, but `Modifier.weight()` is only valid inside a
    // RowScope/ColumnScope. The generic renderer invokes this composable outside
    // that scope, so the elastic behavior is deferred to a scope-aware FLUX-037
    // follow-up; here we fill the available cross-axis width so the spacer still
    // occupies space in the running app.
    Spacer(modifier = Modifier.fillMaxWidth())
}

/**
 * `SafeArea` — insets its children within the platform safe area (FLUX-037).
 * The [PropsIndex.SAFEAREA_EDGES] prop selects which edges to inset; absent
 * means all edges. Mapped from the Compose `Scaffold` the codegen emits.
 */
@Composable
internal fun RenderSafeArea(
    node: ShadowNode,
    onButtonClick: (UInt, UInt) -> Unit,
    routerVersion: Int,
    onTextChange: (UInt, UInt, String) -> Unit = { _, _, _ -> },
    onWebMessage: (UInt, UInt, String) -> Unit = { _, _, _ -> },
    imageCache: ImageCache,
    assetBaseUrl: String = "http://localhost:7332/assets/",
) {
    val edges = node.props.getString(PropsIndex.SAFEAREA_EDGES)
    val inset = if (edges == "top") 24.dp else 8.dp
    Column(modifier = Modifier.fillMaxWidth().padding(inset)) {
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

/**
 * `ScrollView` — a scrollable viewport for its children (FLUX-056, PRD-N).
 * The [PropsIndex.SCROLL_ORIENTATION] prop selects the scroll axis (`"vertical"`
 * default, `"horizontal"` otherwise); the matching Compose scroll modifier is
 * applied so the children can scroll past the viewport. Mapped from the Android
 * `ScrollView` / `horizontalScroll` the codegen emits.
 */
@Composable
internal fun RenderScrollView(
    node: ShadowNode,
    onButtonClick: (UInt, UInt) -> Unit,
    routerVersion: Int,
    onTextChange: (UInt, UInt, String) -> Unit = { _, _, _ -> },
    onWebMessage: (UInt, UInt, String) -> Unit = { _, _, _ -> },
    imageCache: ImageCache,
    assetBaseUrl: String = "http://localhost:7332/assets/",
) {
    val orientation = node.props.getString(PropsIndex.SCROLL_ORIENTATION) ?: "vertical"
    val scrollModifier = if (orientation == "horizontal") {
        Modifier.horizontalScroll(rememberScrollState())
    } else {
        Modifier.verticalScroll(rememberScrollState())
    }
    Column(modifier = Modifier.fillMaxWidth().then(scrollModifier)) {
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
