//  ReconcilerForEach.swift
//  ForEach expansion of the keyed reconciler (FLUX-072 / ADR-0050 /
//  T-330/T-331): deep-clones the template row per list element under
//  per-row derived ids, seeds each row's `itemSlot`, and exposes the row
//  context the executor needs to re-seed and stale-drop events.
//
//  Split out of the former monolithic `ShadowTreeReconciler.swift` (FLUX-088
//  slice 13); the bodies are verbatim.

import Foundation
import UIKit
import FluxUIKit

extension ShadowTreeReconciler {
    /// Expands a `ForEach` node into one cloned row per list element (FLUX-072 / ADR-0050).
    /// Returns the derived child ids plus a map of cloned `ShadowNode`s (so the
    /// recursive `reconcile` finds them). For each element it seeds the row's
    /// `item` signal slot (from `signalMeta[id].itemSlot`) with `list[i]` in the
    /// live graph, so the template row's thunk materialises the right value.
    mutating func expandForEach(
        nodeId: UInt32,
        templateChildIds: [UInt32],
        spliceKeys: [UInt64],
        nodes: [UInt32: ShadowNode]
    ) -> (childIds: [UInt32], expanded: [UInt32: ShadowNode], elements: [FluxValue]) {
        guard let meta = signalMeta[nodeId],
              let itemSlot = meta.itemSlot,
              let listSignal = meta.deps.first,
              let executor = executorRef else { return (templateChildIds, [:], []) }
        let raw = executor.graph.read(listSignal)
        guard case let .list(items) = raw else { return (templateChildIds, [:], []) }
        guard let templateId = templateChildIds.first,
              nodes[templateId] != nil else { return (templateChildIds, [:], []) }
        var childIds: [UInt32] = []
        var expanded: [UInt32: ShadowNode] = [:]
        var elements: [FluxValue] = []
        for (index, element) in items.enumerated() {
            // T-331: use the splice key as the row seed when present (non-zero);
            // fall back to the list index for anonymous (unkeyed) ForEach.
            let key: UInt64 = index < spliceKeys.count ? spliceKeys[index] : 0
            let seed: UInt64 = key != 0 ? key : UInt64(index)
            let rowId = deriveForEachRowId(foreachId: nodeId, seed: seed)
            // The id the caller will reconcile is the *cloned template* node
            // (the inlined row), not the row key: `cloneSubtree` stores the
            // template clone under `deriveForEachChildId(rowId, templateId)`
            // (high bits 0xC0…), whereas `rowId` alone (0x80…) is never a key in
            // `expanded`. Returning `rowId` made `reconcile(rowId)` look up a
            // missing node and silently build nothing — the blank-list bug
            // (FLUX-072 #4).
            let derivedTemplateId = deriveForEachChildId(rowId: rowId, origId: templateId)
            // Deep-clone the template row (incl. any component body inlined at
            // the call site) under per-row derived ids, so each row is a distinct
            // subtree holding its own value instead of sharing the template's
            // signal. The original `itemSlot` is seeded per row by the caller
            // (collectChildViews) right before each row is reconciled.
            var subtree: [UInt32: ShadowNode] = [:]
            var subtreeMeta: [UInt32: NodeSignalMeta] = [:]
            cloneSubtree(templateId, rowId: rowId, nodes: nodes, into: &subtree, meta: &subtreeMeta)
            expanded.merge(subtree) { $1 }
            signalMeta.merge(subtreeMeta) { $1 }
            // Track per-row element for handler dispatch: every derived node
            // inside this row maps to the same (slot, element) so a tap on any
            // child (e.g. Button's derived id) can re-seed `itemSlot` with the
            // correct row value before the VM reads it. Without this the shared
            // slot holds the last row's value and `remove(task)` removes the
            // wrong task.
            for derivedId in subtree.keys {
                forEachRowContext[derivedId] = (itemSlot, element)
            }
            childIds.append(derivedTemplateId)
            elements.append(element)
        }
        return (childIds, expanded, elements)
    }

    /// FNV-1a-32 over a byte slice (D1/D2 normative; shared with the Kotlin host).
    func fnv1a(_ bytes: [UInt8]) -> UInt32 {
        var h: UInt32 = 0x811c_9dc5
        for b in bytes {
            h = (h ^ UInt32(b)) &* 0x0100_0193
        }
        return h
    }
    /// Serializes a `UInt32` into 4 little-endian bytes.
    func leBytes(_ v: UInt32) -> [UInt8] { [
        UInt8(v & 0xFF), UInt8((v >> 8) & 0xFF),
        UInt8((v >> 16) & 0xFF), UInt8((v >> 24) & 0xFF)
    ] }
    /// Serializes a `UInt64` into 8 little-endian bytes.
    func leBytes(_ v: UInt64) -> [UInt8] { [
        UInt8(v & 0xFF), UInt8((v >> 8) & 0xFF), UInt8((v >> 16) & 0xFF),
        UInt8((v >> 24) & 0xFF), UInt8((v >> 32) & 0xFF), UInt8((v >> 40) & 0xFF),
        UInt8((v >> 48) & 0xFF), UInt8((v >> 56) & 0xFF)
    ] }
    /// Derives a stable per-row id: `fnv1a(foreachId u32 LE || 0x2C || seed u64 LE) | 0x8000_0000`.
    /// The 0x2C separator prevents index 0 under `foreachId=1` colliding with index 1
    /// under `foreachId=0`; the 0x80 marker guarantees the id ≥ 0x8000_0000, never a real
    /// server node id (D1/D2).
    func deriveForEachRowId(foreachId: UInt32, seed: UInt64) -> UInt32 {
        var bytes: [UInt8] = leBytes(foreachId)
        bytes.append(0x2C)
        bytes.append(contentsOf: leBytes(seed))
        return fnv1a(bytes) | 0x8000_0000
    }
    /// Derives a stable per-row id for a *child* of an expanded `ForEach` row:
    /// `fnv1a(rowId u64 LE || 0x3F || origId u64 LE) | 0xC000_0000`.
    func deriveForEachChildId(rowId: UInt32, origId: UInt32) -> UInt32 {
        var bytes: [UInt8] = leBytes(UInt64(rowId))
        bytes.append(0x3F)
        bytes.append(contentsOf: leBytes(UInt64(origId)))
        return fnv1a(bytes) | 0xC000_0000
    }
    /// Derives a child id for a *keyed* `WireChild.Splice` item of an expanded
    /// ForEach row — uses the splice `key` (u64) instead of the template's
    /// `origId`. Same FNV-1a stream + 0x3F + 0xC000_0000 marker as
    /// [deriveForEachChildId], but keyed by the wire splice key so keyed
    /// children keep a stable, edit-immune identity (T-331 / D10).
    func deriveForEachKeyChild(rowId: UInt32, key: UInt64) -> UInt32 {
        var bytes: [UInt8] = leBytes(UInt64(rowId))
        bytes.append(0x3F)
        bytes.append(contentsOf: leBytes(key))
        return fnv1a(bytes) | 0xC000_0000
    }

    /// Deep-clones the subtree rooted at `origId` into `expanded`, rewriting each
    /// node's id to a per-row derived id and copying its `signalMeta` so the
    /// cloned prop thunks resolve against the live graph. The cloned node ids are
    /// unique per row, which is what lets multiple `ForEach` rows hold distinct
    /// values instead of sharing one signal.
    func cloneSubtree(
        _ origId: UInt32,
        rowId: UInt32,
        nodes: [UInt32: ShadowNode],
        into expanded: inout [UInt32: ShadowNode],
        meta: inout [UInt32: NodeSignalMeta]
    ) {
        guard let orig = nodes[origId] else { return }
        let newId = deriveForEachChildId(rowId: rowId, origId: origId)
        guard expanded[newId] == nil else { return }
        var childRefs: [Child] = []
        for child in orig.children {
            switch child {
            case let .node(cid):
                cloneSubtree(cid, rowId: rowId, nodes: nodes, into: &expanded, meta: &meta)
                childRefs.append(.node(deriveForEachChildId(rowId: rowId, origId: cid)))
            case let .splice(count, items):
                let newItems = items.map { item -> (key: UInt64, node: UInt32) in
                    // T-331: keyed splice children derive from the splice key
                    // (stable across edits), falling back to node-id derivation
                    // for anonymous splices (key == 0).
                    let derived: UInt32
                    if item.key != 0 {
                        derived = deriveForEachKeyChild(rowId: rowId, key: item.key)
                    } else {
                        derived = deriveForEachChildId(rowId: rowId, origId: item.node)
                    }
                    return (item.key, derived)
                }
                for it in items {
                    cloneSubtree(it.node, rowId: rowId, nodes: nodes, into: &expanded, meta: &meta)
                }
                childRefs.append(.splice(itemCount: count, items: newItems))
            }
        }
        let clone = ShadowNode(
            id: newId,
            kind: orig.kind,
            componentId: orig.componentId,
            props: orig.props,
            childCount: orig.childCount,
            children: childRefs,
            handlerCount: orig.handlerCount,
            handlers: orig.handlers,
            span: orig.span,
            mountHandler: orig.mountHandler,
            cleanupHandler: orig.cleanupHandler,
            isPure: orig.isPure
        )
        expanded[newId] = clone
        if let m = signalMeta[origId] { meta[newId] = m }
    }

    /// Returns the ForEach row context for a derived node id (the (itemSlot,
    /// element) that row was seeded with), or nil when the node is not inside
    /// an expanded ForEach row. Used to re-seed the shared `itemSlot` before
    /// dispatching a handler that captures the loop var.
    func itemContext(for nodeId: UInt32) -> (slot: UInt32, element: FluxValue)? {
        forEachRowContext[nodeId]
    }

    /// True when `nodeId` belonged to a ForEach row that has since been
    /// destroyed (T-330) and has not been re-created since. Events targeting
    /// such ids are stale: the view cannot emit them anymore, and running
    /// their handler would act on a stale shared `itemSlot` — mutating the
    /// WRONG row (the C12 / FLUX-092 bug class). The executor drops such
    /// events instead of dispatching them. Mirrors the Kotlin host's
    /// `ShadowTree.isStaleForEachRow`.
    func isStaleForEachRow(_ nodeId: UInt32) -> Bool {
        destroyedRowSlots[nodeId] != nil && forEachRowContext[nodeId] == nil
    }
}
