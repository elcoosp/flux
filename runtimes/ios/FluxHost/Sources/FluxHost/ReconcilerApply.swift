//  ReconcilerApply.swift
//  Frame ingestion of the keyed reconciler: `apply(_ frame:)` seeds the
//  retained side tables from a decoded frame, reconciles the root, applies
//  the patch list and prunes unreachable state; plus the DevTools
//  snapshot-on-connect replay (`emitSnapshot` / `emitSubtree`, FLUX-039).
//
//  Split out of the former monolithic `ShadowTreeReconciler.swift` (FLUX-088
//  slice 13); the bodies are verbatim.

import Foundation
import UIKit
import FluxUIKit

extension ShadowTreeReconciler {
    /// Reconciles a freshly decoded frame against the current view set.
    /// - Returns: the ids of views that were built, updated, or detached.
    @discardableResult
    mutating func apply(_ frame: FluxFrame) -> ReconcileReport {
        var report = ReconcileReport()
        table.seed(frame.strings)
        // Cache the ADR-0027 signal metadata + thunk bytecode so subsequent
        // dirty reconciliations can re-materialise dynamic props without the
        // full frame.
        signalMeta = frame.signalMeta
        // Merge the frame's component-name table into the retained map rather
        // than replacing it. A Delta (patch) frame carries an *empty*
        // `componentNames`, so a straight assignment would wipe the table the
        // Init frame populated — and the next reconcile could no longer resolve a
        // primitive's `componentId` to its adapter name (e.g. "Column" →
        // `UIStackView`), falling back to an empty `ContainerAdapter` and leaving
        // a blank screen on hot-reload (FLUX-019). Init seeds it; every later
        // frame only adds/refreshes entries.
        for entry in frame.componentNames {
            componentNames[entry.stringId] = entry.value
        }
        var blobs: [Data: [UInt8]] = [:]
        for handler in frame.handlers {
            if let bytecode = handler.bytecode {
                blobs[Data(handler.closure.hash)] = bytecode
            }
        }
        // Audit H12: replacing thunkBlobs on every frame dropped every OTHER
        // thunk's bytecode after a hot reload; merge like thunkHandlerToNode.
        for (hash, blob) in blobs {
            thunkBlobs[hash] = blob
        }
        // Blobs for handlers no longer present in the new frame are removed so
        // stale thunks cannot resurrect:
        let liveHandlerHashes = Set(blobs.keys)
        thunkBlobs = thunkBlobs.filter { liveHandlerHashes.contains($0.key) }
        // Join the frame's handler ids (stable across edits) to each node's
        // prop-thunk (identified by its content hash) so a state-preserving
        // `Handler` patch can find the node to re-materialise. The delta frame
        // carries both `handlers` (id → hash + bytecode) and `signalMeta`
        // (node → thunk hash), which we connect here.
        var handlerHashToId: [Data: UInt32] = [:]
        for handler in frame.handlers {
            handlerHashToId[Data(handler.closure.hash)] = handler.handlerId
        }
        var map: [UInt32: UInt32] = [:]
        for (nid, meta) in frame.signalMeta where meta.thunk != nil {
            // (FLUX-088 split: the former `meta.thunk!.hash` force-unwrap — safe
            // under the `where` guard above but banned on new lines by the
            // FLUX-087 gate — became a binding; identical behavior.)
            if let thunk = meta.thunk, let hid = handlerHashToId[Data(thunk.hash)] {
                map[hid] = nid
            }
        }
        // Merge (don't replace): a delta frame carries its own handlers/signalMeta
        // and must update the reverse map, but a delta that only ships a
        // `Handler` patch (no structural change) has an empty `signalMeta`, so
        // replacing here would wipe the map built by the Init frame and the
        // `applyPatch(.handler)` re-materialize would never find its node.
        for (hid, nid) in map {
            thunkHandlerToNode[hid] = nid
        }
        // A Delta frame carries an EMPTY `nodes` map (only patches). The
        // reconciler's authoritative table is `nodeTable`, retained from the
        // last full frame. Patch targets (`.replace`/`.insert`) carry their new
        // node inline, so merge those over `nodeTable` and hand the merged map to
        // `applyPatch` (and to the Delta root reconcile below) — otherwise
        // `reconcile` looks the node up in an empty map and silently drops the
        // structural patch (blank screen on hot-reload). `nodeTable` is only
        // updated by a full frame, so a Delta never clobbers it.
        var patchNodes = nodeTable
        for patch in frame.patches {
            switch patch {
            case let .replace(_, node), let .insert(_, _, node), let .reattach(_, _, node):
                patchNodes[node.id] = node
            default:
                break
            }
        }
        // Keep the latest full node table so removal can resolve a node's
        // `cleanupHandler` (§18.4) even from a patch frame that only lists deltas.
        // Only a full-tree frame (root != nil) carries the authoritative table;
        // a patch frame has an empty `nodes` and must not clobber it.
        if let root = frame.root {
            nodeTable = frame.nodes
            currentRootId = root.id
            reconcile(nodeId: root.id, parentId: 0, nodes: frame.nodes, report: &report)
        } else if let rootId = currentRootId {
            // A Delta frame carries an EMPTY `nodes` map (only patches). Node ids
            // are not stable across edits in the current pipeline (they derive
            // from byte-accurate source spans), so a text edit shifts every id
            // and the differ emits a `Replace` of the whole subtree rather than a
            // minimal `.handler` patch. The differ's `emit_replace` puts the
            // *new* node's id in `Patch::Replace.id`, so the old root id can no
            // longer be found in `built`/`patchNodes` after application. We
            // therefore retarget `currentRootId` to the new root: it is the
            // replaced/inserted node id that is not referenced as a child of any
            // other node in `patchNodes`. Then reconcile from that id so the new
            // root view is built and presented. Without this the old root is
            // torn down, `currentRootId` keeps pointing at the destroyed id, and
            // the screen goes blank (hot-reload blank-screen bug).
            var candidateRoots: Set<UInt32> = []
            var childIds: Set<UInt32> = []
            for patch in frame.patches {
                switch patch {
                case let .replace(_, node), let .insert(_, _, node):
                    candidateRoots.insert(node.id)
                    for child in node.children {
                        if case let .node(cid) = child { childIds.insert(cid) }
                    }
                default:
                    break
                }
            }
            // The new root is a replaced/inserted node that is itself not a child
            // of another replaced/inserted node.
            let newRootId = candidateRoots.subtracting(childIds).first ?? rootId
            // The node ids are not stable across edits (they derive from
            // byte-accurate source spans), so a text edit shifts every id and the
            // differ emits a `Replace` of the *whole* subtree. The incremental
            // reconcile would then try to reuse stale `built` entries keyed by the
            // old (now-gone) child ids and produce empty view shells — blank
            // screen on hot-reload. When the root is replaced we therefore rebuild
            // the entire tree fresh from `patchNodes` (the same path the Init
            // frame takes, which renders correctly), then adopt `patchNodes` as
            // the new authoritative table. This is a full rebuild rather than a
            // surgical patch, which is acceptable for the cold hot-reload case
            // where every id changed.
            // Audit H3: only wipe when the root was actually replaced. Wiping on
            // every delta frame destroyed all native view identity (scroll/focus/
            // text loss) and skipped adapter.destroy/onCleanup.
            let rootReplaced = newRootId != rootId
            if rootReplaced {
                // A full root replacement destroys every prior view; wipe the
                // entire per-node state, not just `built`, so a long session
                // does not accumulate `signalDeps` / `forEachRowContext` /
                // `thunkHandlerToNode` entries for ids that no longer exist.
                built.removeAll()
                signalDeps.removeAll()
                forEachRowContext.removeAll()
                thunkHandlerToNode.removeAll()
            }
            nodeTable = patchNodes
            currentRootId = newRootId
            reconcile(nodeId: newRootId, parentId: 0, nodes: patchNodes, report: &report)
        }
        for patch in frame.patches {
            applyPatch(patch, nodes: patchNodes, report: &report)
        }
        // DevTools: after the tree is (re)built, replay the full hierarchy so a
        // connected debugger reflects the current node graph even if it attached
        // after the initial mount (snapshot-on-connect, FLUX-039).
        #if DEBUG
        if fluxDevtoolsSink != nil {
            emitSnapshot()
        }
        #endif
        // Audit H4: destroy unreachable subtrees and prune stale ForEach row state.
        // Anything still in `built` that is not reachable from the current tree
        // is stale. The same reachability set also bounds `nodeTable`: a Delta
        // seeds `patchNodes = nodeTable` and reassigns `nodeTable = patchNodes`,
        // so without this prune a long editing session would accumulate every
        // frame's node ids forever (one entry per node per hot-reload).
        if let rootId = currentRootId {
            var reachable = Set<UInt32>()
            func mark(_ id: UInt32) {
                guard !reachable.contains(id) else { return }
                reachable.insert(id)
                if let node = nodeTable[id] {
                    for child in node.children {
                        switch child {
                        case let .node(cid):
                            mark(cid)
                        case let .splice(_, items):
                            for item in items { mark(item.node) }
                        }
                    }
                }
            }
            mark(rootId)
            for (id, builtNode) in built where !reachable.contains(id) {
                builtNode.adapter.destroy(builtNode.view)
                built.removeValue(forKey: id)
            }
            // Prune `nodeTable` to reachable ids. Keep any ids that are in
            // `built` (an in-flight reconcile may still reference them) — but
            // `built` is a subset of reachable after the loop above, so
            // filtering to `reachable` is correct.
            nodeTable = nodeTable.filter { reachable.contains($0.key) }
        }
        return report
    }

    /// Replays the currently-built shadow tree to DevTools as `viewMutation(add)`
    /// events, so a freshly-connected debugger shows the full hierarchy without
    /// waiting for the next mount or interaction. Walks `nodeTable` from the root,
    /// emitting each node with its true parent id and live layout frame.
    ///
    /// Non-mutating: it only reads the built views and node table and emits
    /// telemetry; it never creates or destroys views.
    func emitSnapshot() {
        #if DEBUG
        guard let root = currentRootId else { return }
        emitSubtree(nodeId: root, parentId: 0, nodes: nodeTable)
        #endif
    }

    /// Recursive helper for `emitSnapshot`: emits `nodeId` with `parentId`, then
    /// descends into the node's declared children.
    private func emitSubtree(nodeId: UInt32, parentId: UInt32, nodes: [UInt32: ShadowNode]) {
        #if DEBUG
        guard let node = nodes[nodeId] else { return }
        let rect = (built[nodeId]?.view as? UIView).map {
            Rect(
                x: Double($0.frame.origin.x),
                y: Double($0.frame.origin.y),
                width: Double($0.frame.size.width),
                height: Double($0.frame.size.height)
            )
        }
        fluxDevtoolsEmit(
            .viewMutation(
                nodeId: nodeId,
                nativeViewId: UInt64(nodeId),
                parentId: parentId,
                mutationKind: 0,
                frame: rect,
                componentName: componentNames[node.componentId] ?? "?"
            )
        )
        for child in node.children {
            let childIds: [UInt32]
            switch child {
            case let .node(id):
                childIds = [id]
            case let .splice(_, items):
                childIds = items.map { $0.node }
            }
            for cid in childIds {
                emitSubtree(nodeId: cid, parentId: nodeId, nodes: nodes)
            }
        }
        #endif
    }
}
