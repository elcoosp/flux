//  ReconcilerDirty.swift
//  The signal-dirty walk of the keyed reconciler: `reconcileDirty`
//  re-reconciles only the nodes whose recorded signal dependencies intersect
//  the signals a handler just wrote, plus their ancestors (Perf R1) — the
//  per-dispatch replacement for a whole-tree re-walk.
//
//  Split out of the former monolithic `ShadowTreeReconciler.swift` (FLUX-088
//  slice 13); the bodies are verbatim.

import Foundation
import UIKit
import FluxUIKit

extension ShadowTreeReconciler {
    /// Re-reconciles only the nodes whose recorded signal dependencies intersect
    /// `signalIds` — the signals a handler just wrote — plus their ancestors, so a
    /// changed view is re-parented into its parent (Perf R1). This replaces the
    /// per-dispatch whole-tree re-walk: on a tap only the signal-dependent
    /// subtrees are touched.
    ///
    /// The walk uses the reconciler's own authoritative `nodeTable` (seeded from
    /// every applied frame), NOT a caller-passed copy — mirroring the Android host,
    /// which always reconciles against its own `nodes` map. Passing a separate
    /// `currentNodes` copy from the executor desynced from the built views and
    /// left the router node unreachable, so navigation never re-attached the
    /// active screen.
    ///
    /// A node whose own dependencies changed is always re-applied (even if its raw
    /// prop bytes are unchanged, because the signal(s) behind them may carry new
    /// values). A node that is merely an ancestor of a dirty descendant only
    /// re-attaches its children; a fully clean subtree is never visited.
    @discardableResult
    mutating func reconcileDirty(rootId: UInt32, signalIds: Set<UInt32>) -> ReconcileReport {
        var report = ReconcileReport()
        _ = reconcileDirty(nodeId: rootId, parentId: 0, signalIds: signalIds, nodes: nodeTable, report: &report)
        return report
    }

    /// Recursive worker for `reconcileDirty`. Returns whether this subtree contains
    /// a dirty node, so ancestors know to re-attach their children.
    mutating func reconcileDirty(
        nodeId: UInt32,
        parentId: UInt32 = 0,
        signalIds: Set<UInt32>,
        nodes: [UInt32: ShadowNode],
        report: inout ReconcileReport
    )->Bool{
        guard let node = nodes[nodeId] else { return false }
        let deps = signalDeps[nodeId, default: []]
        let isDirty = !deps.intersection(signalIds).isEmpty

        // Materialise dynamic props (ADR-0027 T14) so a signal write re-evaluates
        // interpolations against the new graph value. For static nodes this is the
        // shipped props unchanged.
        let effectiveProps = materializeProps(for: nodeId, fallbackProps: node.props)

        // Visit children first to find dirty descendants and collect their views.
        // A `ForEach` node's `children` are a *template* splice, not real rows: the
        // rows are expanded lazily by `collectChildViews` from the live list signal.
        // So for a ForEach we must NOT recurse into the template here (that would
        // build a stray template view) — the expansion below handles the real rows.
        var childViews: [AnyObject] = []
        var anyChildDirty = false
        if signalMeta[nodeId]?.itemSlot != nil,
           let itemSlot = signalMeta[nodeId]?.itemSlot,
           let executor = executorRef {
            // A `ForEach` node must be re-expanded from the live list signal on
            // every dirty pass (e.g. when `tasks.push` writes signal 3): the rows
            // are real views, not the template splice. Seed each row's `itemSlot`
            // and reconcile it synchronously so the new/changed rows appear
            // (FLUX-072 #1 — "add task doesn't render"). Without this the list
            // never re-expands and appended tasks are invisible.
            var templateChildIds: [UInt32] = []
            var spliceKeys: [UInt64] = []
            for child in node.children {
                switch child {
                case let .node(id): templateChildIds.append(id)
                case let .splice(_, items):
                    templateChildIds.append(contentsOf: items.map { $0.node })
                    spliceKeys.append(contentsOf: items.map { $0.key })
                }
            }
            #if DEBUG
            NSLog("[FluxRT] ForEach node \(nodeId): expanding \(templateChildIds.count) template children")
            #endif
            let (ids, expanded, elements) = expandForEach(nodeId: nodeId,
                templateChildIds: templateChildIds, spliceKeys: spliceKeys, nodes: nodes)
            #if DEBUG
            NSLog("[FluxRT] ForEach node \(nodeId): expanded to \(ids.count) rows, \(expanded.count) nodes, \(elements.count) elements")
            #endif
            let mergedNodes = nodes.merging(expanded) { $1 }
            for (rowId, element) in zip(ids, elements) {
                executor.seedSignal(itemSlot, element)
                let rowDirty = reconcileDirty(nodeId: rowId, parentId: node.id, signalIds: signalIds, nodes: mergedNodes, report: &report)
                anyChildDirty = anyChildDirty || rowDirty
                if let v = built[rowId]?.view { childViews.append(v) }
            }
        } else {
            for child in node.children {
                let childIds: [UInt32]
                switch child {
                case let .node(id):
                    childIds = [id]
                case let .splice(_, items):
                    childIds = items.map { $0.node }
                }
                for cid in childIds {
                    let childDirty = reconcileDirty(nodeId: cid, parentId: node.id, signalIds: signalIds, nodes: nodes, report: &report)
                    anyChildDirty = anyChildDirty || childDirty
                    if let v = built[cid]?.view { childViews.append(v) }
                }
            }
        }

        let affected = isDirty || anyChildDirty
        guard affected else { return false }

        if let owner = built[nodeId] {
            // Re-materialize a node whose own dependencies changed (R1).
            if isDirty {
                let oldKit = kitProps(owner.runtimeProps, table: currentTable())
                let newKit = kitProps(effectiveProps, table: currentTable())
                owner.adapter.update(owner.view, from: oldKit, to: newKit)
                owner.runtimeProps = effectiveProps
                owner.lastPropHash = propHash(effectiveProps)
                report.updated.append(nodeId)
                // DevTools: report the updated node with its live layout frame.
                #if DEBUG
                let uiv = owner.view as? UIView
                let rect = uiv.map {
                    Rect(
                        x: Double($0.frame.origin.x),
                        y: Double($0.frame.origin.y),
                        width: Double($0.frame.size.width),
                        height: Double($0.frame.size.height)
                    )
                }
                fluxDevtoolsEmit(.viewMutation(nodeId: nodeId, nativeViewId: UInt64(nodeId), parentId: parentId, mutationKind: 0, frame: rect, componentName: componentNames[node.componentId] ?? "?"))
                #endif
            }
            // Re-parent children so a dirty descendant lands in this view. For a
            // Router, navigation (signal 97) changes which single child is active,
            // so `collectChildViews` must be re-run to re-apply `routerActiveChildId`
            // (which filters to exactly the active Screen and builds it). For a
            // `ForEach` (itemSlot != nil) the same re-run re-expands the rows from
            // the live list signal — without this the rows never appear after an
            // `append`/`remove`/clear and the list stays blank (FLUX-072 / ADR-0050).
            // Re-parent children only when the child set actually changed
            // (a child built/detached this pass) OR when the node is a
            // router/ForEach whose active child / row set is dynamic and must
            // be re-derived from the live signal graph.
            //
            // For a plain container (Column/Row/Screen), a prop-only update on a
            // leaf already updated that leaf's view in place via `adapter.update`;
            // the parent's child list is unchanged, so calling `setChildren` would
            // invoke an O(n) identity-reconciliation pass over every child on every
            // dirty leaf — the perf-killing bug behind FLUX-066: 24 re-attach
            // checks per single-signal write on the simulator.
            let isDynamic = node.kind == .router
                || componentNames[node.componentId] == "Router"
                || signalMeta[nodeId]?.itemSlot != nil
            let structuralChange = !report.built.isEmpty || !report.detached.isEmpty
            if isDynamic || structuralChange {
                let views = isDynamic
                    ? collectChildViews(of: node, nodes: nodes, report: &report)
                    : childViews
                if isDynamic {
                    #if DEBUG
                    NSLog("[FluxRT] reconcileDirty router/foreach: collected \(views.count) views for node \(nodeId)")
                    #endif
                }
                owner.adapter.setChildren(views, on: owner.view)
            }
        } else if isDirty {
            // A dirty node that was never built (shouldn't happen on dispatch, but
            // be safe): fall back to a full reconcile of this subtree.
            reconcile(nodeId: nodeId, nodes: nodes, report: &report)
        }
        return true
    }
}
