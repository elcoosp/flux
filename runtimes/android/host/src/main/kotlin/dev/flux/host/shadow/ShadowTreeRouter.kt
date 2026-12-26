package dev.flux.host.shadow

import dev.flux.ui.PropsIndex

/**
 * Router resolution for [ShadowTree] (FLUX-088 split): which child `Screen` a
 * `Router` node renders, chosen by the `RouterNav.navigate` signal
 * (97, ADR-0045 / Appendix F.6).
 */

/** FNV-1a prop-index for the `route` prop name (matches the wire encoder). */
private val ROUTE_PROP_INDEX: UShort = PropsIndex.propIndexForName("route")

/**
 * Resolves the active route string from the `RouterNav.navigate` signal (97).
 *
 * `RouterNav.navigate(target)` writes the argument **record** to signal 97
 * (ADR-0045); the route is that record's first field, an interned string id.
 * Returns the resolved route literal, or `null` when the signal is unset or
 * malformed (in which case callers fall back to the first child screen).
 */
private fun ShadowTree.activeRouteFromSignal(): String? {
    val host = executorRef as? dev.flux.host.FluxExecutor ?: return null
    val raw = host.materializationSignals.read(97u) ?: return null
    // `RouterNav.navigate(target)` writes the target to signal 97 (ADR-0045). The
    // compiler emits `LOAD_STR_CONST` + `CALL_CAP`, so a real tap stores a raw
    // `StrVal` holding the interned route-string id; some seeds wrap it in a
    // `RecordVal` (first field = the id). Accept BOTH shapes, mirroring the iOS
    // `RouterAdapter.routerActiveChildId`, so navigation never silently no-ops
    // (the reported "go to settings does nothing" bug).
    val routeId =
        when (raw) {
            is dev.flux.host.vm.FluxValue.StrVal -> raw.id
            is dev.flux.host.vm.FluxValue.RecordVal -> {
                val field = raw.fields.firstOrNull()?.value ?: return null
                (field as? dev.flux.host.vm.FluxValue.StrVal)?.id ?: return null
            }
            else -> return null
        }
    return stringLookup(routeId)
}

/**
 * Reads a `Screen` node's `route` prop (an interned string id) as a literal.
 * Returns `null` when the node is not a screen or carries no `route`.
 */
private fun ShadowTree.routeOf(node: ShadowNode): String? {
    val field = node.wireProps.fields.firstOrNull { it.first == ROUTE_PROP_INDEX } ?: return null
    val strId = (field.second as? dev.flux.host.wire.WireValue.StrVal)?.id ?: return null
    return stringLookup(strId)
}

/**
 * For a `Router` node, returns the single child `Screen` whose `route` prop
 * matches the active navigation signal (97). When no screen matches — or the
 * signal is unset — returns the first child so the stack always shows a
 * screen. The result drives `setChildren`, which reconciles the visible stack
 * to exactly this screen (Appendix F.6, keyed by node id, no view recreation).
 */
internal fun ShadowTree.routerActiveChild(node: ShadowNode): ShadowNode? {
    val active = activeRouteFromSignal()
    val children = node.children
    if (active != null) {
        for (child in children) {
            if (routeOf(child) == active) return child
        }
    }
    return children.firstOrNull()
}
