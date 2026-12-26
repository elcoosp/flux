package dev.flux.host.shadow

import dev.flux.ui.FluxAdapter
import dev.flux.ui.FluxNativeView
import dev.flux.ui.FluxUiKit

/**
 * Adapter resolution for [ShadowTree] (FLUX-088 split): resolving a wire
 * node's `ComponentId`/kind tag to a dev adapter from the `adapters/ui-kotlin`
 * kit (FLUX-017), and the `out`-projection erasure helper the reconcilers use
 * to invoke `update`/`setChildren`/`destroy`/`bindHandler`.
 */

/**
 * Invokes [block] on the adapter for [componentId]/[kind] (if present),
 * erasing the `out`-projection so `update`/`setChildren`/`destroy`/
 * `bindHandler` can be called. [view] is the view that adapter [create]d.
 */
@Suppress("UNCHECKED_CAST")
internal fun ShadowTree.withAdapter(
    kind: String,
    componentId: UInt,
    view: FluxNativeView,
    block: (FluxAdapter<FluxNativeView>, FluxNativeView) -> Unit,
) {
    val adapter = adapterFor(kind, componentId) ?: return
    block(adapter as FluxAdapter<FluxNativeView>, view)
}

/**
 * Resolves the adapter for [componentId], falling back to the raw [kind] tag.
 * A component-kind node (kind "0", i.e. [NodeKind.component]) that resolves to
 * no primitive adapter is backed by the container adapter, which simply hosts
 * its children (mirrors the iOS dev runtime).
 */
internal fun ShadowTree.adapterFor(
    kind: String,
    componentId: UInt,
): FluxAdapter<*>? {
    val resolved = registry.resolve(componentId) ?: registry.adapterForKind(kind)
    if (resolved != null) return resolved
    // A component-kind node (kind "0", i.e. NodeKind.component) that resolves
    // to no primitive adapter is backed by the container adapter, which
    // simply hosts its children (mirrors the iOS dev runtime).
    return if (kind == "0") {
        FluxUiKit.adapters["container"]?.create()
    } else {
        null
    }
}
