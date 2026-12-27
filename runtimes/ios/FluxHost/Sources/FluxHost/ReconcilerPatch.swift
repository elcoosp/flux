//  ReconcilerPatch.swift
//  Patch application and teardown of the keyed reconciler: `applyPatch`
//  handles update/remove/replace/insert/reorder/reattach/handler patches,
//  and `destroySubtree`/`cleanupSideTables` tear down views and prune the
//  per-node side tables.
//
//  Split out of the former monolithic `ShadowTreeReconciler.swift` (FLUX-088
//  slice 13); the bodies are verbatim.

import Foundation
import UIKit
import FluxUIKit

extension ShadowTreeReconciler {
    /// Recursively destroys `id` and every descendant reachable through
    /// `nodeTable`, cleaning their views and side-table entries. Mirrors the
    /// Kotlin host's `ShadowTree.destroySubtree`. Called from `.remove` and
    /// `.replace` so a structural edit does not leave orphaned `built` views
    /// or `signalDeps` / `forEachRowContext` entries for the removed subtree.
    mutating func destroySubtree(_ id: UInt32) {
        if let node = nodeTable[id] {
            for child in node.children {
                switch child {
                case let .node(cid):
                    destroySubtree(cid)
                case let .splice(_, items):
                    for item in items { destroySubtree(item.node) }
                }
            }
        }
        if let existing = built.removeValue(forKey: id) {
            existing.adapter.destroy(existing.view)
        }
        cleanupSideTables(for: id)
    }

    /// Removes every per-node side-table entry keyed by `id`, so a node that
    /// was destroyed or replaced does not leave stale state behind. Mirrors
    /// the Kotlin host's `ShadowTree.destroySubtree` cleanup.
    ///
    /// `signalMeta` and `componentNames` are frame-level snapshots (replaced
    /// wholesale on each frame), so they are not touched here. `thunkBlobs` is
    /// frame-scoped (filtered per frame). The three maps cleaned here are the
    /// per-node ones that accumulate across an editing session.
    mutating func cleanupSideTables(for id: UInt32) {
        signalDeps.removeValue(forKey: id)
        // T-330: remember destroyed rows (bounded) so a queued event targeting
        // them can be recognised as stale and dropped (see `isStaleForEachRow`).
        if let (slot, _) = forEachRowContext[id] {
            destroyedRowSlots[id] = slot
            // Each destroy records at most one id, so a single eviction keeps
            // the dictionary at the cap.
            if destroyedRowSlots.count > Self.destroyedRowHistoryCap,
               let oldest = destroyedRowSlots.keys.first {
                destroyedRowSlots.removeValue(forKey: oldest)
            }
        }
        forEachRowContext.removeValue(forKey: id)
        // `thunkHandlerToNode` is keyed by handler id, not node id; drop every
        // entry that maps back to this node.
        thunkHandlerToNode = thunkHandlerToNode.filter { $0.value != id }
        // NOTE: `nodeTable` is deliberately NOT pruned here. The `.replace`
        // path calls `destroySubtree` on the patch's *new* id (the differ emits
        // `Replace { id: new_id }` for a kind change); removing that id here
        // would delete the entry the frame-boundary assignment just added,
        // leaving `nodeTable` and `currentRootId` inconsistent. `nodeTable` is
        // instead pruned once per frame to what is reachable from
        // `currentRootId` — see the reachability prune at the end of `apply`.
    }

    /// Applies a single patch to the built views.
    mutating func applyPatch(_ patch: Patch, nodes: [UInt32: ShadowNode], report: inout ReconcileReport) {
        switch patch {
        case let .update(id, changes, removals):
            guard let existing = built[id] else { return }
            var props = existing.runtimeProps
            for removal in removals { props.removeAll { $0.index == removal } }
            for change in changes { props.removeAll { $0.index == change.index }; props.append(change) }
            let oldKit = kitProps(existing.runtimeProps, table: currentTable())
            let newKit = kitProps(props, table: currentTable())
            existing.adapter.update(existing.view, from: oldKit, to: newKit)
            existing.runtimeProps = props
            report.updated.append(id)

        case let .remove(id):
            // Run the node's `onCleanup` block (§18.4) before tearing down its
            // native view, so resources it acquired in `onMount` are released.
            if let node = nodeTable[id], let cleanup = node.cleanupHandler {
                (executorRef as? FluxExecutor)?.runLifecycle(cleanup)
            }
            // Recursively destroy the whole subtree: a `Remove` removes the node
            // AND its descendants, so a non-recursive destroy would leak every
            // child view + side-table entry (Kotlin's `destroySubtree` recurses).
            if built[id] != nil { report.detached.append(id) }
            destroySubtree(id)

        case let .replace(id, node):
            // A `Replace` destroys the previous instance and its descendants.
            destroySubtree(id)
            reconcile(nodeId: node.id, nodes: nodes, report: &report)

        case let .insert(_, _, node):
            reconcile(nodeId: node.id, nodes: nodes, report: &report)

        case let .reorder(parentId, keys):
            guard let parent = built[parentId] else { return }
            let views = keys.compactMap { built[$0]?.view }
            parent.adapter.setChildren(views, on: parent.view)

        case let .reattach(old, new, node):
            // Phase 3 state preservation: re-key the live instance from `old` to
            // `new` WITHOUT destroying and rebuilding it, so its signal state,
            // refs, scroll position and text input survive a structural edit
            // (e.g. `Column` → `Row`, or a re-spanned subtree) that changed the
            // node's id but not its component identity.
            guard let existing = built.removeValue(forKey: old) else {
                // No live instance to preserve (first appearance as `new`):
                // build it fresh rather than going blank.
                reconcile(nodeId: new, nodes: nodes, report: &report)
                return
            }
            // Preserve the built view + adapter (state lives in the native view
            // and the adapter's per-node closure table). Only the key changes.
            let preserved = existing
            built[new] = preserved
            nodeTable[new] = node
            // Keep the retained signal-deps map coherent for dirty walks.
            if let deps = signalDeps[old] { signalDeps[new] = deps }
            // Re-materialise props against the new node shape and push the delta
            // to the (preserved) native view.
            let newProps = materializeProps(for: new, fallbackProps: node.props)
            let oldKit = kitProps(preserved.runtimeProps, table: currentTable())
            let newKit = kitProps(newProps, table: currentTable())
            preserved.adapter.update(preserved.view, from: oldKit, to: newKit)
            preserved.runtimeProps = newProps
            preserved.lastPropHash = propHash(newProps)
            preserved.isRouter = node.kind == .router || componentNames[node.componentId] == "Router"
            built[new] = preserved
            report.updated.append(new)
            // Re-parent children from the preserved node so a nested dirty child
            // lands correctly; handler bindings are retained (handler ids are
            // stable across the reattach).
            let childViews = collectChildViews(of: node, nodes: nodes, report: &report)
            if let owner = built[new] {
                owner.adapter.setChildren(childViews, on: owner.view)
            }

        case let .handler(id, _):
            // A state-preserving handler swap. `apply` already re-registered the
            // new bytecode via `frame.handlers`, so the executor's closure table
            // is current. If this handler is a node's prop thunk, re-materialise
            // that node's dynamic props so a thunk-body edit (e.g. a changed
            // string literal) takes effect immediately, without waiting for a
            // signal change (FR hot-reload). Non-thunk handlers (e.g. `onClick`)
            // need no view mutation here.
            guard let nodeId = thunkHandlerToNode[id], let existing = built[nodeId] else { return }
            let newProps = materializeProps(for: nodeId, fallbackProps: existing.runtimeProps)
            let oldKit = kitProps(existing.runtimeProps, table: currentTable())
            let newKit = kitProps(newProps, table: currentTable())
            existing.adapter.update(existing.view, from: oldKit, to: newKit)
            existing.runtimeProps = newProps
            report.updated.append(nodeId)
        }
    }
}
