package dev.flux.host.shadow

import dev.flux.host.FluxExecutor as HostExecutor
import dev.flux.host.onNodeRemoved
import dev.flux.ui.FluxExecutor
import dev.flux.host.wire.ClosureRef
import dev.flux.host.wire.Patch
import dev.flux.host.wire.PropDiff
import dev.flux.host.wire.WireChild
import dev.flux.host.wire.WireNode
import dev.flux.host.vm.debug.TelemetryBridge
import dev.flux.host.vm.debug.TelemetryEvent

/**
 * Patch application for [ShadowTree] (FLUX-088 split): the delta-patch replay
 * (`Replace`/`Update`/`Insert`/`Remove`/`Handler`/`Reattach`), including the
 * DevTools `ViewMutation` reporting and the state-preserving `Reattach`
 * re-keying (roadmap Phase 3, ADR-0027).
 */

/**
 * Applies one decoded [patch] against the live tree. Structural patches carry
 * their `WireNode`s inline (resolvable through [patchIndex], the frame's merged
 * `Replace`/`Insert` index — see `ShadowTreeApplyFrame.kt`).
 */
internal fun ShadowTree.applyPatch(
    patch: Patch,
    patchIndex: Map<UInt, WireNode>,
    executor: FluxExecutor,
) {
    executorRef = executor
    when (patch.tag.toInt()) {
        0x01 -> applyReplacePatch(patch, patchIndex, executor)
        0x02 -> applyUpdatePatch(patch)
        0x03 -> applyInsertPatch(patch, executor)
        0x04 -> applyRemovePatch(patch, executor)
        0x06 -> applyHandlerPatch(patch)
        0x07 -> applyReattachPatch(patch, patchIndex, executor)
        else -> { /* Reorder/unknown tags are no-ops for the MLP host */ }
    }
}

/**
 * `Replace`: whole-tree (root) replacement re-keys the tree from the merged
 * `patchIndex` (node ids are unstable across edits, FLUX-019); inner-node
 * replacement swaps the built node into its parent's child slot.
 */
private fun ShadowTree.applyReplacePatch(
    patch: Patch,
    patchIndex: Map<UInt, WireNode>,
    executor: FluxExecutor,
) {
    val wire = patch.node ?: return
    if (patch.id == root?.id) {
        // Whole-tree (root) replacement: node ids are unstable across
        // edits, so a text edit ships a `Replace` of the current root
        // id. Tear the old subtree down and reassign `root` so the
        // renderer mounts the freshly built tree (blank-screen-on-hot-
        // reload bug, FLUX-019). The merged `patchIndex` lets the new
        // root resolve its children (they arrive as sibling `Replace`
        // patches), unlike a one-node map which produced empty shells.
        root?.let { destroySubtree(it) }
        val built = build(wire, patchIndex, executor, depth = 0u)
        root = built
        nodes.clear()
        parents.clear()
        collect(built)
        return
    }
    val built = build(wire, patchIndex, executor, depth = 0u)
    val existing = nodes[patch.id]
    if (existing != null) {
        val parentId = parents[patch.id]
        parentId?.let { pid ->
            val parent = nodes[pid] ?: return@let
            val idx = parent.children.indexOfFirst { it.id == patch.id }
            if (idx >= 0) {
                destroySubtree(existing)
                parent.children[idx] = built
            }
        }
    }
    built.children.forEach { parents[it.id] = built.id }
    nodes[patch.id] = built
    collect(built)
}

/** `Update`: merge the prop diff, re-materialise, and skip no-op prop sets. */
private fun ShadowTree.applyUpdatePatch(patch: Patch) {
    val node = nodes[patch.id] ?: return
    val diff = patch.diff ?: return
    val merged = mergeProps(node.wireProps, diff)
    // ADR-0027 (FA-IRWIRE): materialise dynamic props for the merged
    // field set before sending to the adapter.
    val newKit = materializeProps(merged.fields, patch.id)
    // `@pure` skip (§18.10): a pure node whose raw props are
    // referentially equal is a function of its props — nothing to do.
    // (No reconcile count: the node was not revisited — see G6.)
    if (node.isPure && merged.fields == node.wireProps.fields) {
        skippedPureCount++
        emitTrace(TraceEvent.SkipUnchanged(seq = lastSeq, id = patch.id))
        return
    }
    // T5/R2: skip the adapter update when raw props AND the child-id
    // list are identical — no native mutation is required.
    if (merged.fields == node.wireProps.fields && !childListChanged(node, merged.childIds)) {
        skippedUnchangedCount++
        emitTrace(TraceEvent.SkipUnchanged(seq = lastSeq, id = patch.id))
        return
    }
    // Materialize old + new kits exactly once, on genuine change.
    node.wireProps = WireProps(merged.fields, merged.childIds)
    node.props = newKit
    reconciled[patch.id] = (reconciled[patch.id] ?: 0) + 1
    updatedCount++
    propMaterializations += 2u
    withAdapter(node.kind, node.componentId, node.view) { adapter, view ->
        adapter.update(view, newKit)
    }
    // DevTools: report the view mutation so the component tree shows
    // the live node graph. The host crate is Android-free and drives
    // in-memory adapter views, so geometry (frame) is unavailable here
    // — it is filled by the platform shell (ADR-0048). `null` still
    // records node presence in the DevTools state.
    emitViewMutation(nodeId = node.id, nativeViewId = node.view.nodeId, parentId = parents[patch.id] ?: 0u, mutationKind = 0u)
    emitTrace(TraceEvent.Update(seq = lastSeq, id = patch.id))
}

/** `Insert`: build the node under its parent and re-reconcile the child list. */
private fun ShadowTree.applyInsertPatch(
    patch: Patch,
    executor: FluxExecutor,
) {
    val wire = patch.node ?: return
    val parent = nodes[patch.parentId] ?: return
    val built = build(wire, mapOf(wire.id to wire), executor, depth = 0u)
    val idx = patch.index.toInt().coerceIn(0, parent.children.size)
    parent.children.add(idx, built)
    parents[built.id] = patch.parentId
    built.children.forEach { parents[it.id] = built.id }
    nodes[built.id] = built
    collect(built)
    emitTrace(
        TraceEvent.SetChildren(
            seq = lastSeq,
            id = parent.id,
            n = parent.children.size.toUInt(),
        ),
    )
    withAdapter(parent.kind, parent.componentId, parent.view) { adapter, view ->
        adapter.setChildren(view, parent.children.map { it.id }, parent.children.map { it.view })
    }
    // DevTools: report the newly-created node so the component tree
    // shows the live node graph (geometry is unavailable in the
    // Android-free host crate; the shell fills it — ADR-0048).
    emitViewMutation(nodeId = built.id, nativeViewId = built.view.nodeId, parentId = patch.parentId, mutationKind = 0u)
}

/** `Remove`: detach the node, fire `onCleanup`, and tear down its subtree. */
private fun ShadowTree.applyRemovePatch(
    patch: Patch,
    executor: FluxExecutor,
) {
    val node = nodes.remove(patch.id) ?: return
    parents[patch.id]?.let { pid ->
        nodes[pid]?.children?.removeIf { it.id == patch.id }
        parents.remove(patch.id)
    }
    // Fire the node's `onCleanup` lifecycle hook (§18.4) before the
    // view is torn down, so teardown side effects run live.
    (executor as? HostExecutor)?.onNodeRemoved(patch.id)
    destroySubtree(node)
    detachedCount++
    emitTrace(TraceEvent.Detach(seq = lastSeq, id = patch.id))
    // DevTools: report the removed node (mutation_kind 1) so the
    // component tree drops it from the live node graph.
    emitViewMutation(nodeId = patch.id, nativeViewId = node.view.nodeId, parentId = parents[patch.id] ?: 0u, mutationKind = 1u)
}

/**
 * `Handler`: rebind the view's closure and, when the handler is a node's prop
 * thunk, re-materialise the node's dynamic props so a thunk-body edit (e.g. a
 * changed string literal) takes effect immediately (FR hot-reload). Non-thunk
 * handlers (e.g. onClick) need no view mutation here.
 */
private fun ShadowTree.applyHandlerPatch(patch: Patch) {
    val node = nodes[patch.id] ?: return
    val closure: ClosureRef = patch.closure ?: return
    node.view.setProperty("closureRef", closure)
    val nodeId = thunkHandlerToNode[patch.id] ?: return
    val target = nodes[nodeId] ?: return
    val newProps = materializeProps(target.wireProps.fields, target.id)
    withAdapter(target.kind, target.componentId, target.view) { a, v -> a.update(v, newProps) }
    updatedCount++
    emitTrace(TraceEvent.Update(seq = lastSeq, id = nodeId))
}

/**
 * `Reattach` (roadmap Phase 3): preserve the live instance's state across a
 * structural edit that changed the node id but not its component identity
 * (e.g. Column → Row, or a re-spanned subtree). Re-key the built ShadowNode
 * from oldId to newId instead of tearing it down and rebuilding (which would
 * reset state).
 */
private fun ShadowTree.applyReattachPatch(
    patch: Patch,
    patchIndex: Map<UInt, WireNode>,
    executor: FluxExecutor,
) {
    val wire = patch.node ?: return
    val existing =
        nodes.remove(patch.oldId) ?: run {
            // No live instance to preserve: build the replacement fresh
            // rather than going blank.
            val built = build(wire, patchIndex + (wire.id to wire), executor, depth = 0u)
            nodes[built.id] = built
            collect(built)
            return
        }
    // Re-key the SAME live instance from oldId to newId so its signal
    // state, refs and scroll/focus survive (ShadowNode is a class with
    // an immutable `id`, so we re-key the map entry, not the node).
    nodes[patch.newId] = existing
    // Keep the parent/child + signal-dep maps coherent for dirty walks.
    parents[patch.oldId]?.let { parents[patch.newId] = it }
    parents.remove(patch.oldId)
    signalDeps[patch.oldId]?.let { signalDeps[patch.newId] = it }
    signalDeps.remove(patch.oldId)
    reconciled[patch.newId] = (reconciled[patch.newId] ?: 0) + 1
    // Re-materialise props against the new node shape and push the
    // delta to the (preserved) native view; handler bindings are
    // retained (handler ids are stable across the reattach).
    val newProps = materializeProps(wire.props, patch.newId)
    withAdapter(existing.kind, existing.componentId, existing.view) { a, v ->
        a.update(v, newProps)
    }
    existing.wireProps = WireProps(wire.props, childIdList(wire))
    existing.props = newProps
    // Rebuild the child subtree under the preserved instance so a
    // nested dirty child lands correctly (children reuse build()).
    val childIndex = patchIndex + (wire.id to wire)
    existing.children.clear()
    for (child in wire.children) {
        val childId = childIdOf(child) ?: continue
        val childWire = childIndex[childId] ?: continue
        existing.children.add(build(childWire, childIndex, executor, depth = 1u))
    }
    withAdapter(existing.kind, existing.componentId, existing.view) { a, v ->
        a.setChildren(v, existing.children.map { it.id }, existing.children.map { it.view })
    }
    emitTrace(TraceEvent.Update(seq = lastSeq, id = patch.newId))
    updatedCount++
}

/** DevTools view-mutation report (the component tree's live node graph feed). */
private fun ShadowTree.emitViewMutation(
    nodeId: UInt,
    nativeViewId: UInt,
    parentId: UInt,
    mutationKind: UInt,
) {
    if (TelemetryBridge.sink == null) return
    TelemetryBridge.emit(
        TelemetryEvent.ViewMutation(
            nodeId = nodeId,
            nativeViewId = nativeViewId.toULong(),
            parentId = parentId,
            mutationKind = mutationKind.toUByte(),
            frame = null,
        ),
    )
}

/** True when [node]'s resolved child id list differs from [fresh] (T5). */
private fun childListChanged(
    node: ShadowNode,
    fresh: List<UInt>,
): Boolean = node.wireProps.childIds != fresh

/** Extracts the child node id from a [WireChild] (used by Reattach). */
internal fun childIdOf(child: WireChild): UInt? =
    when (child) {
        is WireChild.Node -> child.id
        is WireChild.Splice -> child.items.firstOrNull()?.second
    }

/** Applies [diff] on top of [base], returning a new wire-prop bag. */
internal fun mergeProps(
    base: WireProps,
    diff: PropDiff,
): WireProps {
    val fields = base.fields.toMutableList()
    for ((idx, value) in diff.changes) {
        val pos = fields.indexOfFirst { it.first == idx }
        if (pos >= 0) fields[pos] = idx to value else fields.add(idx to value)
    }
    fields.removeIf { (idx, _) -> diff.removals.any { it == idx } }
    return WireProps(fields, base.childIds)
}
