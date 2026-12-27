package dev.flux.host.shadow

import dev.flux.host.FluxExecutor as HostExecutor
import dev.flux.host.onNodeCreated
import dev.flux.ui.FluxExecutor
import dev.flux.host.wire.WireChild
import dev.flux.host.wire.WireNode
import dev.flux.ui.FluxUiKit
import java.lang.ref.WeakReference

/**
 * Node build + teardown for [ShadowTree] (FLUX-088 split): the recursive
 * `ShadowNode` construction from wire nodes (adapter resolution, prop
 * materialization, R1 signal-dep recording, ForEach expansion hookup) and the
 * symmetric `destroySubtree` teardown with bounded stale-row bookkeeping.
 */

/** The child node ids of a wire node (`Splice` items fall back to their first id). */
internal fun childIdList(wire: WireNode): List<UInt> =
    wire.children.map {
        when (it) {
            is WireChild.Node -> it.id
            is WireChild.Splice -> it.items.firstOrNull()?.second ?: 0u
        }
    }

/**
 * Builds a [ShadowNode] (and its subtree) from [wire], resolving children by
 * id. Records signal dependencies (R1) and a raw prop hash (T5) so later
 * reconciles can skip unchanged subtrees without re-materializing kits.
 */
internal fun ShadowTree.build(
    wire: WireNode,
    index: Map<UInt, WireNode>,
    executor: FluxExecutor,
    depth: UInt,
): ShadowNode {
    val isForEach = signalMeta[wire.id]?.itemSlot != null || signalMetaOverride[wire.id]?.itemSlot != null
    val adapter =
        if (isForEach) {
            FluxUiKit.adapters["container"]?.create()
        } else {
            adapterFor(wire.kind, wire.componentId)
        }
    // ADR-0027 (FA-IRWIRE): materialise dynamic props (interpolations, signal
    // reads) by running the node's prop thunk against the live graph. Stored
    // `wireProps` keep the shipped (raw) fields for diffing; the adapter
    // receives the materialised kit.
    val props = materializeProps(wire.props, wire.id)
    val view =
        adapter?.create(wire.id)
            ?: error(
                "no adapter registered for component ${wire.componentId} " +
                    "(kind \"${wire.kind}\", node ${wire.id})",
            )
    propMaterializations++
    withAdapter(wire.kind, wire.componentId, view) { a, v -> a.update(v, props) }
    val childIds = childIdList(wire)
    val node = createShadowNode(wire, adapter?.kind, childIds, props, view)
    reconciled[wire.id] = (reconciled[wire.id] ?: 0) + 1
    builtCount++
    emitTrace(TraceEvent.Build(seq = lastSeq, id = wire.id))
    buildChildren(node, wire, index, executor, depth, isForEach)
    mountChildren(node, wire, view, adapter?.kind)
    withAdapter(wire.kind, wire.componentId, view) { a, v -> a.bindHandler(v, props, WeakReference(executor), wire.id) }
    (executor as? HostExecutor)?.onNodeCreated(wire.id)
    emitTrace(
        TraceEvent.SetChildren(
            seq = lastSeq,
            id = wire.id,
            n = node.children.size.toUInt(),
        ),
    )
    emitTrace(TraceEvent.Mount(seq = lastSeq, id = wire.id))
    return node
}

/**
 * Assembles the [ShadowNode] for [wire]: the kind resolves to the adapter's
 * tag (e.g. "text", "column", "container"; the wire carries the raw NodeKind
 * enum the Compose renderer cannot switch on directly) and the R1 signal-dep
 * set is seeded (see [signalDepsFrom] plus the router's navigation-signal
 * subscription, ADR-0045).
 */
private fun ShadowTree.createShadowNode(
    wire: WireNode,
    adapterKind: String?,
    childIds: List<UInt>,
    props: dev.flux.ui.Props,
    view: dev.flux.ui.FluxNativeView,
): ShadowNode {
    val deps =
        (
            signalMeta[wire.id]?.deps?.toMutableSet()
                ?: signalMetaOverride[wire.id]?.deps?.toMutableSet()
                ?: mutableSetOf()
        ).apply {
            addAll(signalDepsFrom(wire.props))
            if (adapterKind == ROUTER_KIND) add(NAVIGATION_ROUTE_SIGNAL_ID)
        }
    return ShadowNode(
        id = wire.id,
        kind = adapterKind ?: error("adapter kind missing for node ${wire.id}"),
        componentId = wire.componentId,
        key = null,
        isPure = wire.isPure,
        wireProps = WireProps(wire.props, childIds),
        propsState = propsStateFactory(props),
        view = view,
        signalDeps = deps,
    )
}

/**
 * Builds the child rows: ForEach rows expand through [expandForEach] (FLUX-072
 * / ADR-0050); static children resolve through [expandedIndex] (per-row
 * clones) then the frame [index]. Per-row `itemSlot` seeding happens
 * IMMEDIATELY before each row build so all rows materialise against their own
 * element, not the last one's (FLUX-092).
 */
private fun ShadowTree.buildChildren(
    node: ShadowNode,
    wire: WireNode,
    index: Map<UInt, WireNode>,
    executor: FluxExecutor,
    depth: UInt,
    isForEach: Boolean,
) {
    val childWireIds =
        if (isForEach) {
            // Capture the template row so a later dispatch that appends to /
            // removes from the list can re-expand the ForEach without a fresh
            // frame (FLUX-072 / ADR-0050 dynamic re-expansion).
            val templateRowId = childIdList(wire).firstOrNull()
            if (templateRowId != null) index[templateRowId]?.let { forEachTemplate[wire.id] = it }
            expandForEach(wire, index, executor)
        } else {
            wire.children.map { childIdOf(it) }
        }
    for (childId in childWireIds) {
        val childWire = expandedIndex[childId] ?: index[childId] ?: continue
        forEachRowContext[childId]?.let { (slot, element) ->
            (executor as? HostExecutor)?.materializationSignals?.write(slot, element)
        }
        node.children.add(build(childWire, index, executor, depth + 1u))
    }
}

/**
 * Mounts the built children onto the adapter: a `Router` shows only its active
 * child screen (Appendix F.6, ADR-0045), everything else reconciles the full
 * ordered child list.
 */
private fun ShadowTree.mountChildren(
    node: ShadowNode,
    wire: WireNode,
    view: dev.flux.ui.FluxNativeView,
    adapterKind: String?,
) {
    withAdapter(wire.kind, wire.componentId, view) { a, v ->
        if (adapterKind == ROUTER_KIND) {
            val active = routerActiveChild(node)
            if (active != null) {
                a.setChildren(v, listOf(active.id), listOf(active.view))
            }
        } else {
            a.setChildren(v, node.children.map { it.id }, node.children.map { it.view })
        }
    }
}

/**
 * Tears down [node] and its entire subtree (destroy views + clear state).
 * T-330: destroyed ForEach rows are remembered (bounded) so a queued event
 * targeting them can be recognised as stale and dropped (see
 * [ShadowTree.isStaleForEachRow]).
 */
internal fun ShadowTree.destroySubtree(node: ShadowNode) {
    for (child in node.children) destroySubtree(child)
    forEachRowContext[node.id]?.let { (slot, _) ->
        destroyedRowSlots[node.id] = slot
        while (destroyedRowSlots.size > DESTROYED_ROW_HISTORY_CAP) {
            destroyedRowSlots.remove(destroyedRowSlots.keys.first())
        }
    }
    signalDeps.remove(node.id)
    nodes.remove(node.id)
    parents.remove(node.id)
    reconciled.remove(node.id)
    // A destroyed ForEach row (or any derived id) leaves per-node context
    // in `forEachRowContext` / `signalMetaOverride`; drop it here so a long
    // editing session cannot accumulate entries for ids that no longer
    // resolve. `signalMetaOverride` is also frame-cleared at applyFrame
    // start, but doing it here keeps the tables coherent for the rest of
    // the current frame.
    forEachRowContext.remove(node.id)
    signalMetaOverride.remove(node.id)
    withAdapter(node.kind, node.componentId, node.view) { adapter, view -> adapter.destroy(view) }
}
