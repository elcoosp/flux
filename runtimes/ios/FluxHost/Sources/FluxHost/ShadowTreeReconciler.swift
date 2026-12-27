//  ShadowTreeReconciler.swift
//  Keyed reconciler (FLUX-006 scope item 5) over the deserialized shadow tree,
//  now driving the real `FluxUIKit` adapter kit (FLUX-016).
//
//  On each frame the reconciler walks the node table against the set of
//  already-built native views. Nodes are matched by their stable `NodeId`
//  (Appendix C §C.1 / D §D.3) and `Splice` children by their `u64` keys (D §D.4),
//  so existing native views are mutated in place (prop `update`) rather than
//  recreated. Only genuinely new nodes trigger `adapter.create()`; only removed
//  nodes trigger `adapter.destroy()`. This is what lets the runtime assert view
//  identity is preserved across updates, pushes and pops.
//
//  Split out of the former monolithic `ShadowTreeReconciler.swift` (FLUX-088
//  slice 13): frame ingestion + DevTools snapshot live in
//  `ReconcilerApply.swift`, patch application + teardown in
//  `ReconcilerPatch.swift`, the build walk in `ReconcilerReconcile.swift`,
//  the signal-dirty walk in `ReconcilerDirty.swift`, ForEach expansion and
//  id derivation in `ReconcilerForEach.swift`, router child resolution in
//  `ReconcilerRouter.swift`, and thunk prop materialisation in
//  `ReconcilerProps.swift`. Bodies are verbatim; the state fields and the
//  cross-file helpers were widened from `private` to internal because the
//  per-responsibility extensions live in sibling files (internal is
//  invisible outside the module, so the public API surface is unchanged).

import Foundation
import UIKit
import FluxUIKit

/// A node whose native view has been built and is being kept alive.
@MainActor
final class BuiltNode {
    /// The adapter that built and owns `view` (retains per-node state).
    let adapter: AnyFluxAdapter
    /// The native UIKit view or view controller.
    let view: AnyObject
    /// The most recent runtime props, so subsequent updates can compute a diff.
    var runtimeProps: [Prop]
    /// Content hash of `runtimeProps` from the last reconciliation, used by the
    /// `@pure` subtree skip (G6) to detect unchanged props without re-walking
    /// the children.
    var lastPropHash: UInt64
    /// Whether this node is a `Router` (resolved by the registered adapter name
    /// "Router" — the server lowers a router as a *component* with
    /// `componentId="Router"`, so matching the wire `NodeKind` misses it; Android
    /// detects a router the same way, via the adapter's kind string). Drives the
    /// navigation-signal (97) subscription and the active-child re-filter.
    var isRouter: Bool

    init(adapter: AnyFluxAdapter, view: AnyObject, runtimeProps: [Prop], lastPropHash: UInt64 = 0, isRouter: Bool = false) {
        self.adapter = adapter
        self.view = view
        self.runtimeProps = runtimeProps
        self.lastPropHash = lastPropHash
        self.isRouter = isRouter
    }
}

/// Drives native UIKit views from a stream of `ShadowNode` trees using an
/// `AdapterRegistry` and the real adapters from `FluxUIKit`.
@MainActor
struct ShadowTreeReconciler {
    // The reconciler state is internal (not `private`) so the
    // per-responsibility extension files (`Reconciler*.swift`) can operate on
    // it; internal is invisible outside the module.
    let registry: AdapterRegistry
    /// The host coordinator adapters dispatch events back into.
    weak var executorRef: FluxExecutor?
    /// Built views keyed by node id. Persists across frames so identities are
    /// stable and view state survives updates/pushes/pops.
    var built: [UInt32: BuiltNode]
    /// The most recent full node table, used to resolve a removed node's
    /// `cleanupHandler` (§18.4) at removal time.
    var nodeTable: [UInt32: ShadowNode] = [:]
    /// Per-node signal dependencies recorded from the node's props (R1). A prop
    /// whose value is `.int(s)` is treated as a read of signal `s`, so a write to
    /// `s` marks the node dirty. Populated during reconcile and consulted by
    /// `reconcileDirty`.
    var signalDeps: [UInt32: Set<UInt32>] = [:]

    /// Reverse map from a prop-thunk's stable handler id to the node that owns
    /// it, so a state-preserving `Patch::Handler` updating the thunk body can
    /// re-materialise the node's dynamic props immediately (FR hot-reload).
    /// Keyed by the server-assigned handler id — stable across edits — NOT the
    /// thunk's content hash, which changes whenever the body changes.
    var thunkHandlerToNode: [UInt32: UInt32] = [:]

    /// The node id of the root view in the currently applied tree. Tracked so a
    /// Delta frame (which may ship a `Replace` of the root when node ids are not
    /// stable across edits) can rebuild and re-present the root view instead of
    /// tearing it down and leaving a blank screen (hot-reload blank-screen bug).
    var currentRootId: UInt32?

    /// The interning string table for this reconciler. Kept in sync from every
    /// applied frame's `strings` so prop resolution never depends on reaching
    /// back into the executor. A reference type (ADR-0027 T14) so the VM can
    /// intern thunk-derived strings (STR_CONCAT results) into the same instance
    /// the kit resolves from.
    var table: MaterializationStringTable = MaterializationStringTable()

    /// Per-node signal-graph metadata (ADR-0027 §T13/T14), captured from the
    /// most recently applied frame. Drives thunk materialisation on reconcile.
    var signalMeta: [UInt32: NodeSignalMeta] = [:]
    /// Component-id → adapter-name bindings (Appendix D §D.9), captured from the
    /// most recently applied frame. Kept separate from the string resolver so a
    /// component id never collides with a prop string id.
    var componentNames: [UInt32: String] = [:]
    /// Lookup of prop-thunk bytecode by closure hash (the 8-byte BLAKE3), sliced
    /// from the frame's shared handler blob. Populated on every applied frame so
    /// a dirty node can re-run its thunk against the live signal graph.
    var thunkBlobs: [Data: [UInt8]] = [:]
    /// Per-row ForEach item context: every derived node id inside an expanded
    /// ForEach row maps to the (itemSlot, element) that row was seeded with.
    /// Used to re-seed the shared `itemSlot` with the tapped row's element
    /// before dispatching a handler that captures `task` (the ForEach loop var).
    /// Without this, all rows share the last seeded value and `remove(task)`
    /// always removes the last element (FLUX-072 remove bug).
    var forEachRowContext: [UInt32: (slot: UInt32, element: FluxValue)] = [:]

    /// Bounded history of ForEach row ids destroyed since their last
    /// (re-)creation, mapped to the `itemSlot` they seeded. Drives
    /// `isStaleForEachRow`: an event targeting a destroyed row must be dropped,
    /// because the view cannot emit it anymore and running its handler would
    /// act on a stale shared `itemSlot` — removing the WRONG row (the C12 /
    /// FLUX-092 bug class). Entries for re-created ids are harmless: the
    /// predicate also requires the id to be absent from `forEachRowContext`,
    /// and the cap bounds the dictionary for long editing sessions. Mirrors
    /// the Kotlin host's `ShadowTree.destroyedRowSlots`.
    var destroyedRowSlots: [UInt32: UInt32] = [:]

    /// Cap on `destroyedRowSlots`; oldest entries evict in insertion order.
    static let destroyedRowHistoryCap = 512

    /// Creates a reconciler bound to `registry` and `executor`.
    /// `table` is the shared string table (same instance as the executor's)
    /// so strings interned at dispatch time resolve at materialize time.
    init(registry: AdapterRegistry, executor: FluxExecutor? = nil, table: MaterializationStringTable) {
        self.registry = registry
        self.executorRef = executor
        self.table = table
        self.built = [:]
    }

    /// Points the reconciler (and every adapter it builds) at the host
    /// coordinator, so native controls can dispatch handlers without retaining
    /// the runtime.
    mutating func setExecutor(_ executor: FluxExecutor?) {
        executorRef = executor
    }

    /// Snapshot of every per-node side-table's size, for the invariant test
    /// that asserts they stay bounded by the current tree size across a long
    /// editing session. Internal so `@testable import FluxHost` reaches it.
    /// Current root id, for invariant tests that assert the reconciler's
    /// authoritative `nodeTable` actually tracks the *current* tree.
    var debugCurrentRootId: UInt32? { currentRootId }

    /// The set of node ids currently in the authoritative `nodeTable`. Used by
    /// the invariant test to prove stale ids do not linger.
    var debugNodeTableKeys: Set<UInt32> { Set(nodeTable.keys) }

    var debugSideTableCounts: [String: Int] {
        [
            "built": built.count,
            "nodeTable": nodeTable.count,
            "signalDeps": signalDeps.count,
            "thunkHandlerToNode": thunkHandlerToNode.count,
            "forEachRowContext": forEachRowContext.count,
        ]
    }

    /// The currently built native view for `nodeId`, if any (for test assertions).
    func view(for nodeId: UInt32)->AnyObject?{
        built[nodeId]?.view
    }

    /// The native view of the currently applied root, resolved from the
    /// reconciler's own `currentRootId` (kept correct across both full and Delta
    /// frames). The executor's `rootView` delegates here so a Delta that replaces
    /// the root (node ids unstable across edits) still presents the new root
    /// instead of reading a stale, destroyed id and going blank.
    var rootView: AnyObject? {
        guard let id = currentRootId else { return nil }
        return built[id]?.view
    }
}

/// A summary of one reconciliation pass.
struct ReconcileReport: Sendable {
    /// Node ids for which a new native view was built.
    var built: [UInt32] = []
    /// Node ids whose props were applied to an existing view.
    var updated: [UInt32] = []
    /// Node ids detached (removed) this pass.
    var detached: [UInt32] = []
}
