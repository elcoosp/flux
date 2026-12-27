//  ReconcilerReconcile.swift
//  The build walk of the keyed reconciler: `reconcile` builds or updates a
//  node's native view (materialising its dynamic props first, binding
//  handlers once, running `onMount` once) and recurses through
//  `collectChildViews`, which hands the built child views to the parent
//  adapter and expands ForEach rows synchronously per element (FLUX-072 /
//  ADR-0050).
//
//  Split out of the former monolithic `ShadowTreeReconciler.swift` (FLUX-088
//  slice 13); the bodies are verbatim.

import Foundation
import UIKit
import FluxUIKit

extension ShadowTreeReconciler {
    /// Reconciles the node `nodeId` (resolved from `nodes`) against the built
    /// set, recursing into its children, then handing the child views to the
    /// parent adapter.
    mutating func reconcile(nodeId: UInt32, parentId: UInt32 = 0, nodes: [UInt32: ShadowNode], report: inout ReconcileReport) {
        guard let node = nodes[nodeId] else { return }
        // Materialise dynamic props (ADR-0027 T14): for a node with a prop thunk
        // this runs the thunk against the live signal graph; for static nodes it
        // returns the shipped props unchanged. Reused everywhere below so the
        // signal deps, kit props, and stored runtime props stay consistent.
        let effectiveProps = materializeProps(for: nodeId, fallbackProps: node.props)
        // Record which signals this node's props read, so a later signal write can
        // mark it dirty without walking the whole tree (R1). A dynamic node uses
        // its thunk's captured `deps`; a static node reads whatever signal refs
        // survive in its shipped props.
        let metaDeps = signalMeta[nodeId]?.deps ?? []
        var deps = Set(metaDeps).union(effectiveProps.compactMap { $0.value.asInt }.compactMap { UInt32(exactly: $0) })
        // A `Router` node must re-reconcile whenever its navigation target
        // changes, so it subscribes to the `RouterNav.navigate` signal (97, ADR-0045).
        // The server lowers a router as a *component* with `componentId="Router"`
        // (the same way Android does — `adapter?.kind == "router"`), so we detect
        // it by the resolved adapter name, not the wire `NodeKind`, which would
        // miss it and leave navigation dead.
        let isRouter = node.kind == .router || componentNames[node.componentId] == "Router"
        if isRouter {
            deps.insert(Self.navigationRouteSignalId)
        }
        signalDeps[nodeId] = deps
        if let existing = built[nodeId] {
            // A `@pure` node whose props' content hash is unchanged depends on
            // nothing else, so its entire subtree is stable: skip re-reconciling
            // it (G6). We still update the recorded hash below.
            let newHash = propHash(effectiveProps)
            if node.isPure, existing.lastPropHash == newHash {
                return
            }
            // Only push an `update` when the props actually changed (R2). When the
            // hash matches we skip `adapter.update` entirely — the view already
            // reflects these props — but still recurse into children below, since
            // a descendant may have changed via a patch.
            if existing.lastPropHash != newHash {
                let oldKit = kitProps(existing.runtimeProps, table: currentTable())
                let newKit = kitProps(effectiveProps, table: currentTable())
                existing.adapter.update(existing.view, from: oldKit, to: newKit)
                existing.runtimeProps = effectiveProps
                existing.lastPropHash = newHash
                report.updated.append(nodeId)
                // DevTools: report the updated node with its live layout frame
                // (the view is a real `UIView`, so geometry is available here).
                #if DEBUG
                let uiv = existing.view as? UIView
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
        } else {
            // A `Component` node (Appendix C) is a host-side container: it has no
            // primitive adapter of its own, so it hosts its children in a plain
            // `UIView`. Its `componentId` is the interned component name, which
            // collides with primitive ids on the wire, so we must branch on `kind`
            // rather than resolving `componentId` through the registry. Primitives
            // resolve through the registry by id; any still-unbound id degrades to
            // a container rather than crashing (B8).
            let adapter: AnyFluxAdapter
            if signalMeta[nodeId]?.itemSlot != nil {
                // A `ForEach` node hosts its expanded rows: it must lay them out
                // vertically (like a `Column`) so the rows get intrinsic height
                // and become visible. A plain `ContainerAdapter` is a zero-height
                // `UIView` that clips its children and hides the whole list
                // (FLUX-072 #3).
                adapter = AnyFluxAdapter(ColumnAdapter(executor: executorRef))
            } else if node.kind == .component {
                adapter = AnyFluxAdapter(ContainerAdapter(executor: executorRef))
            } else if let name = componentNames[node.componentId],
                      let prim = registry.make(named: name, executor: executorRef) {
                adapter = prim
            } else {
                adapter = AnyFluxAdapter(ContainerAdapter(executor: executorRef))
            }
            let kit = kitProps(effectiveProps, table: currentTable())
            let view = adapter.create()
            adapter.update(view, from: Props(), to: kit)
            let hash = propHash(effectiveProps)
            built[nodeId] = BuiltNode(adapter: adapter, view: view, runtimeProps: effectiveProps, lastPropHash: hash, isRouter: isRouter)
            report.built.append(nodeId)
            // DevTools: report the newly-built node so the component tree shows
            // the live node graph. Geometry (frame) is unavailable until the view
            // is laid out, so it is sent on the first update instead.
            #if DEBUG
            fluxDevtoolsEmit(.viewMutation(nodeId: nodeId, nativeViewId: UInt64(nodeId), parentId: parentId, mutationKind: 0, frame: nil, componentName: componentNames[node.componentId] ?? "?"))
            #endif
            // Bind handlers once, at build time — re-binding on every frame
            // would stack UIControl actions (ButtonAdapter adds one per call).
            for handlerId in node.handlers {
                adapter.bindHandler(handlerId, to: view, nodeId: nodeId)
            }
            // Run the node's `onMount` block exactly once, on first build (G5).
            if let mount = node.mountHandler {
                (executorRef as? FluxExecutor)?.runLifecycle(mount)
            }
        }

        // Build/refresh children first, then hand them to the parent adapter.
        let childViews = collectChildViews(of: node, nodes: nodes, report: &report)
        if let owner = built[nodeId] {
            owner.adapter.setChildren(childViews, on: owner.view)
        }
    }

    /// Builds (or refreshes) the children of `node` and returns their views,
    /// in declared order.
    mutating func collectChildViews(of node: ShadowNode, nodes: [UInt32: ShadowNode], report: inout ReconcileReport) -> [AnyObject] {
        var views: [AnyObject] = []
        // A `Router` presents only the active-route `Screen` (ADR-0045): it must
        // not build/reconcile the hidden sibling screens, so we scope the walk to
        // the single active child id returned by `routerActiveChildId`.
        let activeChildId = (node.kind == .router || componentNames[node.componentId] == "Router") ? routerActiveChildId(node, nodes: nodes) : nil
        for child in node.children {
            let childIds: [UInt32]
            var spliceKeys: [UInt64] = []
            switch child {
            case let .node(id):
                childIds = [id]
            case let .splice(_, items):
                childIds = items.map { $0.node }
                spliceKeys = items.map { $0.key }
            }
            let expandedChildIds: [UInt32]
            let mergedNodes: [UInt32: ShadowNode]
            if signalMeta[node.id]?.itemSlot != nil,
               let itemSlot = signalMeta[node.id]?.itemSlot,
               let executor = executorRef {
                // `expandForEach` deep-clones each template row (incl. any component
                // body inlined at the call site) under per-row derived ids and
                // returns the matching list elements. We must seed each row's
                // `itemSlot` with its own element and reconcile that row
                // *synchronously* — interleaving seed+build per row is what keeps
                // every row bound to its own value. A single shared itemSlot
                // seeded once for all rows would leave every row showing the last
                // element (the multi-row ForEach bug, FLUX-072 / ADR-0050).
                let (ids, expanded, elements) = expandForEach(nodeId: node.id, templateChildIds: childIds, spliceKeys: spliceKeys, nodes: nodes)
                expandedChildIds = ids
                mergedNodes = nodes.merging(expanded) { $1 }
                for (rowId, element) in zip(ids, elements) {
                    guard activeChildId == nil || rowId == activeChildId else { continue }
                    executor.seedSignal(itemSlot, element)
                    reconcile(nodeId: rowId, parentId: node.id, nodes: mergedNodes, report: &report)
                    if let v = built[rowId]?.view { views.append(v) }
                }
            } else {
                expandedChildIds = childIds
                mergedNodes = nodes
                for cid in expandedChildIds {
                    guard activeChildId == nil || cid == activeChildId else { continue }
                    reconcile(nodeId: cid, parentId: node.id, nodes: mergedNodes, report: &report)
                    if let v = built[cid]?.view { views.append(v) }
                }
            }
        }
        return views
    }
}
