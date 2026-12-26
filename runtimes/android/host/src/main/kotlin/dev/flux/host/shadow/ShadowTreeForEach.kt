package dev.flux.host.shadow

import dev.flux.ui.FluxExecutor
import dev.flux.host.FluxExecutor as HostExecutor
import dev.flux.host.vm.FluxValue
import dev.flux.host.wire.WireChild
import dev.flux.host.wire.NodeSignalMeta
import dev.flux.host.wire.WireNode

/**
 * ForEach expansion for [ShadowTree] (FLUX-088 split): one `ForEach` wire node
 * with a template `Splice` row is instantiated as one row per list element,
 * with per-row derived ids (`ShadowTreeForEachIds.kt`), per-row `itemSlot`
 * seeding (FLUX-092) and dynamic re-expansion on list-signal change
 * (FLUX-072 / ADR-0050 / T-331).
 */

/**
 * Expands a `ForEach` wire node into the concrete row child ids for its
 * *current* list value (FLUX-072 / ADR-0050). The lowered tree ships one
 * `ForEach` node whose `Splice` child is a single template row; the host
 * must instantiate one row per list element, binding each row's `item`
 * signal (`signalMeta[id].itemSlot`) to `list[i]` before materialising its
 * props.
 *
 * Returns the expanded row ids (registered in [expandedIndex] as cloned
 * `WireNode`s seeded with their element value) so the caller can build them
 * like any other child. For a non-ForEach node (no `itemSlot` metadata) it
 * returns the static child ids unchanged, so existing nodes are untouched.
 */
internal fun ShadowTree.expandForEach(
    wire: WireNode,
    index: Map<UInt, WireNode>,
    executor: FluxExecutor,
): List<UInt> {
    val meta = signalMeta[wire.id] ?: return childIdList(wire)
    val itemSlot = meta.itemSlot ?: return childIdList(wire)
    val listSignal = meta.deps.firstOrNull() ?: return childIdList(wire)
    val templateRowId =
        childIdList(wire).firstOrNull()
            ?: return childIdList(wire)
    val templateRow = index[templateRowId] ?: return childIdList(wire)
    val list =
        (executor as? HostExecutor)?.materializationSignals?.read(listSignal)
            as? FluxValue.ListVal ?: return childIdList(wire)
    val templateMeta = signalMeta[templateRowId]
    // T-331: capture splice key seeds from the ForEach's splice child so
    // reconcileForEach can re-derive identical row ids later. Keys are
    // u64 from the wire; fall back to index when no splice or empty.
    val spliceKeys =
        wire.children
            .filterIsInstance<WireChild.Splice>()
            .firstOrNull()
            ?.items
            ?.map { it.first } ?: emptyList()
    forEachSpliceKeys[wire.id] = spliceKeys
    val expanded = mutableListOf<UInt>()
    for ((i, elem) in list.items.withIndex()) {
        val seed = spliceKeys.getOrNull(i)?.takeIf { it != 0uL } ?: i.toULong()
        val rowId = deriveForEachRowId(wire.id, seed)
        val childIds = linkedSetOf<UInt>()
        val clonedWire = cloneWireNode(templateRow, rowId = rowId, outIds = childIds, index = index)
        expandedIndex[rowId] = clonedWire
        if (templateMeta != null) signalMetaOverride[rowId] = templateMeta
        elem?.let { element ->
            childIds.forEach { forEachRowContext[it] = itemSlot to element }
            forEachRowContext[rowId] = itemSlot to element
        }
        expanded.add(rowId)
    }
    return expanded
}

/**
 * Re-expands a `ForEach` node after its backing list signal changed (a
 * handler `append`/`remove`/`clear`). Expansion happens only in `build` at
 * frame-apply time, so a dispatch that mutates the list left the rows frozen
 * at their initial count — the reported To-Do bug where adding a task never
 * shows a new row (FLUX-072 / ADR-0050).
 *
 * Mirrors the `build` expansion: it seeds each row's `item` signal slot with
 * `list[i]`, builds (or re-materialises) one row per element using the
 * template captured at build time, destroys rows that disappeared, and
 * re-attaches the new child list to the adapter. The list value is read
 * live from the signal graph so it always reflects the post-dispatch state.
 *
 * @param node the previously-built `ForEach` shadow node to re-expand.
 */
internal fun ShadowTree.reconcileForEach(node: ShadowNode) {
    val foreachId = node.id
    val meta = signalMeta[foreachId] ?: return
    val itemSlot = meta.itemSlot ?: return
    val listSignal = meta.deps.firstOrNull() ?: return
    val template = forEachTemplate[foreachId] ?: return
    val host = executorRef as? HostExecutor ?: return
    val list =
        host.materializationSignals.read(listSignal) as? FluxValue.ListVal ?: return
    val templateMeta = signalMeta[template.id] ?: signalMetaOverride[template.id]
    val spliceKeys = forEachSpliceKeys[foreachId] ?: emptyList()
    val desired = desiredRowIds(list, foreachId, template, itemSlot, templateMeta, spliceKeys)
    // Tear down rows that no longer exist in the list.
    for (child in node.children.toList()) {
        if (child.id !in desired) {
            destroySubtree(child)
            nodes.remove(child.id)
            parents.remove(child.id)
        }
    }
    // Build new rows and re-materialise existing ones against the freshly
    // seeded `item` slot so each row shows its own list element.
    val newChildren = rebuildRows(list, foreachId, template, itemSlot, spliceKeys, host)
    node.children.clear()
    node.children.addAll(newChildren)
    node.wireProps = WireProps(node.wireProps.fields, newChildren.map { it.id })
    withAdapter(node.kind, node.componentId, node.view) { a, v ->
        a.setChildren(v, newChildren.map { it.id }, newChildren.map { it.view })
    }
}

/**
 * One desired row per current list element (T-331: splice-key seeds so row
 * ids are stable across re-expansion), cloned from the template and seeded
 * into `expandedIndex` / `signalMetaOverride` / `forEachRowContext`.
 */
private fun ShadowTree.desiredRowIds(
    list: FluxValue.ListVal,
    foreachId: UInt,
    template: WireNode,
    itemSlot: UInt,
    templateMeta: NodeSignalMeta?,
    spliceKeys: List<ULong>,
): LinkedHashSet<UInt> {
    val desired = linkedSetOf<UInt>()
    list.items.forEachIndexed { i, elem ->
        val seed = spliceKeys.getOrNull(i)?.takeIf { it != 0uL } ?: i.toULong()
        val rowId = deriveForEachRowId(foreachId, seed)
        val rootId = deriveForEachChildId(rowId, template.id)
        val childIds = linkedSetOf<UInt>()
        expandedIndex[rootId] = cloneWireNode(template, rowId, childIds, wireIndex)
        if (templateMeta != null) signalMetaOverride[rootId] = templateMeta
        elem?.let { element ->
            childIds.forEach { forEachRowContext[it] = itemSlot to element }
            forEachRowContext[rootId] = itemSlot to element
        }
        desired.add(rootId)
    }
    return desired
}

/**
 * Builds (or re-materialises) one row per list element against the freshly
 * seeded `itemSlot` so each row shows its own element. Mirrors iOS
 * `graph.write(ctx.slot, ctx.element)` (FLUX-092): the element is in scope,
 * write it directly.
 */
private fun ShadowTree.rebuildRows(
    list: FluxValue.ListVal,
    foreachId: UInt,
    template: WireNode,
    itemSlot: UInt,
    spliceKeys: List<ULong>,
    host: HostExecutor,
): List<ShadowNode> =
    list.items.mapIndexed { i, elem ->
        val seed = spliceKeys.getOrNull(i)?.takeIf { it != 0uL } ?: i.toULong()
        val rowId = deriveForEachRowId(foreachId, seed)
        val rootId = deriveForEachChildId(rowId, template.id)
        val child =
            nodes[rootId] ?: run {
                val childIds = linkedSetOf<UInt>()
                val wire =
                    expandedIndex[rootId]
                        ?: cloneWireNode(template, rowId, childIds, wireIndex)
                elem?.let { element ->
                    childIds.forEach { forEachRowContext[it] = itemSlot to element }
                }
                val built = build(wire, wireIndex, host, 1u)
                nodes[rootId] = built
                parents[rootId] = foreachId
                built
            }
        elem?.let { element -> host.materializationSignals.write(itemSlot, element) }
        val kit = materializeProps(child.wireProps.fields, child.id)
        child.props = kit
        reconciled[child.id] = (reconciled[child.id] ?: 0) + 1
        updatedCount++
        propMaterializations += 1u
        withAdapter(child.kind, child.componentId, child.view) { a, v -> a.update(v, kit) }
        child
    }

/**
 * Recursively deep-clones [template] into a per-row wire subtree, rewriting
 * each node's id via [deriveForEachChildId]. Populates [outIds] with every
 * derived id (the row root + all descendants) so the caller can register
 * them in `forEachRowContext`. Mirrors iOS `cloneSubtree`.
 * Also populates [expandedIndex] with each cloned child WireNode so that
 * `build` can look them up by their derived id.
 */
internal fun ShadowTree.cloneWireNode(
    template: WireNode,
    rowId: UInt,
    outIds: MutableSet<UInt>,
    index: Map<UInt, WireNode>,
): WireNode {
    val newId = deriveForEachChildId(rowId, template.id)
    outIds.add(newId)
    // Mirror iOS cloneSubtree: copy the original node's signalMeta for the
    // derived id so prop-thunk materialisation resolves against the live graph.
    signalMeta[template.id]?.let { signalMetaOverride[newId] = it }
    val newChildren =
        template.children.map { child ->
            when (child) {
                is WireChild.Node -> cloneNodeChild(child, rowId, outIds, index)
                is WireChild.Splice -> cloneSpliceChild(child, rowId, outIds, index)
            }
        }
    return template.copy(id = newId, children = newChildren)
}

/** Clones a plain (node-reference) template child under [rowId]. */
private fun ShadowTree.cloneNodeChild(
    child: WireChild.Node,
    rowId: UInt,
    outIds: MutableSet<UInt>,
    index: Map<UInt, WireNode>,
): WireChild.Node {
    val childId = deriveForEachChildId(rowId, child.id)
    val childWire = expandedIndex[child.id] ?: index[child.id]
    if (childWire != null) {
        val cloned = cloneWireNode(childWire, rowId, outIds, index)
        expandedIndex[cloned.id] = cloned
    }
    return WireChild.Node(childId)
}

/**
 * Clones a keyed splice template child: T-331 — keyed children derive from
 * the splice key (stable across edits), not the template node id; anonymous
 * splices (key == 0) fall back to node-id derivation.
 */
private fun ShadowTree.cloneSpliceChild(
    child: WireChild.Splice,
    rowId: UInt,
    outIds: MutableSet<UInt>,
    index: Map<UInt, WireNode>,
): WireChild.Splice {
    val newItems =
        child.items.map { (key, nodeId) ->
            val childId =
                if (key != 0uL) {
                    deriveForEachKeyChild(rowId, key)
                } else {
                    deriveForEachChildId(rowId, nodeId)
                }
            val childWire = expandedIndex[nodeId] ?: index[nodeId]
            if (childWire != null) {
                val cloned = cloneWireNode(childWire, rowId, outIds, index)
                expandedIndex[cloned.id] = cloned
            }
            key to childId
        }
    return WireChild.Splice(newItems)
}
