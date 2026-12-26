package dev.flux.host.shadow

import dev.flux.host.AdapterRegistry
import dev.flux.host.BuildFlags
import dev.flux.host.FluxExecutor as HostExecutor
import dev.flux.ui.FluxExecutor
import dev.flux.host.vm.FluxValue
import dev.flux.host.wire.NodeSignalMeta
import dev.flux.host.wire.WireNode
import dev.flux.ui.Props

/**
 * Bound on the destroyed-row history kept for stale-event detection
 * ([ShadowTree.isStaleForEachRow]) — old entries are evicted in insertion
 * order once the cap is reached, so long editing sessions stay bounded.
 */
internal const val DESTROYED_ROW_HISTORY_CAP = 512

/**
 * Stable map key for a closure content hash.
 *
 * A Flux `ClosureRef.hash` is an 8-byte BLAKE3 digest carried as a Kotlin
 * `ByteArray`. `ByteArray` has identity-based `hashCode()`/`equals()` on the
 * JVM, so using it directly as a `HashMap` key misses on equal-content-but-
 * distinct instances (the signal-meta thunk and the handler table carry the
 * same hash bytes but as separate `ByteArray`s). We fold the eight bytes into a
 * single `ULong`, which has value-based equality, mirroring how iOS keys thunk
 * bytecode by `Data` (content-hashed). Both the insert (handler table) and the
 * lookup (signal-meta thunk) go through this, so the hash is interpreted
 * identically on both sides.
 */
internal fun thunkKey(hash: ByteArray): ULong {
    var acc = 0uL
    for (b in hash) acc = (acc shl 8) or (b.toULong() and 0xFFu)
    return acc
}

/**
 * The host render tree: a map of [ShadowNode]s keyed by id, plus the adapter
 * registry that translates IR nodes into native views.
 *
 * The shadow tree is the source of truth for *structure* (the dev server owns
 * the IR; the host owns the signal graph — ADR-0002). Patches from the wire (or
 * a full-tree Init frame) mutate it through [applyFrame]; the reconciler then
 * drives the adapters so the native view subtree matches.
 *
 * Resolution goes through the [AdapterRegistry], which maps an interned
 * `ComponentId` (carried on every wire node) to a dev adapter from the
 * `adapters/ui-kotlin` kit (FLUX-017).
 *
 * **Dirty-set reconcile (ADR-0027 Phase 1 + R1).** A handler dispatch writes a
 * set of signals; only the nodes whose prop expressions read those signals may
 * change. [reconcileDirty] descends *just* the subtrees containing a dirty node
 * — a clean sibling is never visited (independent of tree size) — and
 * re-materializes old/new prop kits only for nodes that actually change
 * (T5/R2). The view-identity guarantee (EndToEndTest) holds: nodes that are not
 * built/updated keep their exact `FluxNativeView` instance.
 *
 * **FLUX-088 module layout.** The former 1502-line monolith is split into
 * single-responsibility extension modules around this state root, mirroring
 * how the Rust `flux-devserver` pipeline split kept `pipeline.rs` as the state
 * root: frame application lives in `ShadowTreeApplyFrame.kt`, patch
 * application in `ShadowTreeApplyPatch.kt`, node build/teardown in
 * `ShadowTreeBuild.kt`, ForEach expansion in `ShadowTreeForEach.kt` (pure id
 * derivation in `ShadowTreeForEachIds.kt`), prop materialization in
 * `ShadowTreeMaterialize.kt`, routing in `ShadowTreeRouter.kt` and adapter
 * resolution in `ShadowTreeAdapter.kt`. This file keeps only the state and the
 * small public query surface.
 *
 * @property registry the adapter registry, keyed by `ComponentId`. Mutated in
 *   place as string-table deltas arrive so the tree always resolves against the
 *   latest `Init` frame.
 */
public class ShadowTree(
    internal var registry: AdapterRegistry,
) {
    internal val nodes = LinkedHashMap<UInt, ShadowNode>()
    internal val parents = LinkedHashMap<UInt, UInt>()

    /** Per-frame clones of expanded ForEach row `WireNode`s, keyed by derived id. */
    internal val expandedIndex = LinkedHashMap<UInt, WireNode>()

    /** Expansion-time `signalMeta` overrides for derived ForEach row ids. */
    internal val signalMetaOverride = LinkedHashMap<UInt, NodeSignalMeta>()

    /**
     * Per-row (itemSlot, element) captured so a handler tap inside a ForEach row
     * can re-seed the shared `itemSlot` before the VM reads it — removing the
     * correct row instead of the last one (FLUX-092). Mirrors iOS
     * `forEachRowContext`.
     */
    internal val forEachRowContext = LinkedHashMap<UInt, Pair<UInt, FluxValue>>()

    /** Template row `WireNode` for each ForEach node id, captured at build time so
     * [reconcileForEach] can re-expand rows on list-signal change without a frame.
     */
    internal val forEachTemplate = LinkedHashMap<UInt, WireNode>()

    /** Per-ForEach splice key seeds (one per list element, or empty when
     * the splice is anonymous), captured at build time so
     * [reconcileForEach] can re-derive the same row ids on a list-signal
     * change without the wire node (T-331). Empty list → fall back to index.
     */
    internal val forEachSpliceKeys = LinkedHashMap<UInt, List<ULong>>()

    /**
     * Bounded history of ForEach row ids destroyed since their last
     * (re-)creation, mapped to the `itemSlot` they seeded. Drives
     * [isStaleForEachRow]: an event targeting a destroyed row must be dropped,
     * because the view cannot emit it anymore and running its closure would
     * act on a stale shared `itemSlot` — removing the WRONG row (the C12 /
     * FLUX-092 bug class). Entries for re-created ids are harmless: the
     * predicate also requires the id to be absent from [forEachRowContext],
     * and the cap bounds the map for long editing sessions.
     */
    internal val destroyedRowSlots = LinkedHashMap<UInt, UInt>()
    internal var root: ShadowNode? = null

    /** Snapshot of the Init frame's wire index, stored so [reconcileForEach]
     * can deep-clone ForEach template children with per-row derived ids
     * (FLUX-092). */
    internal var wireIndex: Map<UInt, WireNode> = emptyMap()
    internal var executorRef: FluxExecutor? = null

    // Resolves interned string ids (wire `StrVal`) to their text. Rebuilt from
    // each frame's string table in `applyFrame` so `kitFromWire` can materialize
    // real strings instead of raw ids (Appendix D §D.9). Kept in a persistent
    // map so a Delta frame can *merge* its changed strings into the strings
    // already shipped by earlier frames, rather than dropping them.
    internal var stringLookupTable: MutableMap<UInt, String> = HashMap()
    internal var stringLookup: (UInt) -> String? = { stringLookupTable[it] }

    /**
     * The `kind` tag the wire assigns a `Router` node (Appendix F.6). Tests and
     * the adapter registry use the same string, so it lives in one place.
     */
    internal val ROUTER_KIND: String = "router"

    /**
     * The signal `RouterNav.navigate(target)` writes its target into (ADR-0045).
     * The registry stores the whole argument record there; this tree reads the
     * record's first field (the route string id) to decide which `Screen` shows.
     */
    internal val NAVIGATION_ROUTE_SIGNAL_ID: UInt = 97u

    // How many times each node's view has been reconciled (built or updated).
    // Used by the `@pure` skip (§18.10) and observable in tests.
    internal val reconciled = LinkedHashMap<UInt, Int>()

    // Per-node signal dependencies (R1): signal ids whose int-valued props this
    // node reads. Built during build/apply; consulted on every dispatch.
    internal val signalDeps = LinkedHashMap<UInt, MutableSet<UInt>>()

    // ADR-0027 (FA-IRWIRE) per-node signal metadata, keyed by node id, captured
    // from the most recently applied frame so dirty reconciles can re-run thunks.
    internal var signalMeta: Map<UInt, NodeSignalMeta> = emptyMap()

    // Lookup of prop-thunk bytecode by closure hash, sliced from the frame's
    // shared handler blob. Populated on every applied frame so a dirty node can
    // re-materialise its dynamic props against the live signal graph.
    internal var thunkBlobs: Map<ULong, ByteArray> = emptyMap()

    // Reverse map from a prop-thunk's stable handler id to the node that owns it,
    // so a state-preserving Handler patch updating the thunk body can
    // re-materialise the node's dynamic props immediately (FR hot-reload). Keyed
    // by the server-assigned handler id — stable across edits — NOT the thunk's
    // content hash, which changes whenever the body changes.
    internal var thunkHandlerToNode: MutableMap<UInt, UInt> = mutableMapOf()

    // Cumulative reconcile counters (reconcile-counters-and-budgets.md).
    internal var builtCount = 0u
    internal var updatedCount = 0u
    internal var skippedUnchangedCount = 0u
    internal var skippedPureCount = 0u
    internal var detachedCount = 0u
    internal var propMaterializations = 0u

    // Monotonic script-step counter, incremented once per apply/dispatch step so
    // each `step_end` trace event carries a unique `i` (reconcile-trace-format.md).
    internal var stepCount = 0u

    // The frame sequence number of the most recent apply (for trace events).
    internal var lastSeq = 0u

    /**
     * Trace sink (INV-2): when non-null, every reconcile step emits a
     * [TraceEvent] line. Production leaves this `null` so the hot path allocates
     * nothing and pays no serialization cost.
     */
    public var trace: ((TraceEvent) -> Unit)? = null

    /**
     * Creates the `MutableState` backing each node's [ShadowNode.props]. Defaults
     * to a plain `mutableStateOf`; the app overrides it (it is the same object
     * the renderer reads, so Compose observes in-place prop mutations).
     */
    public var propsStateFactory: (Props) -> androidx.compose.runtime.MutableState<Props> =
        { androidx.compose.runtime.mutableStateOf(it) }

    /** The current root node, or `null` before an Init frame is applied. */
    public val rootNode: ShadowNode? get() = root

    /**
     * Emits [event] only under [BuildFlags.DEBUG] (brittleness 8d). A sink
     * attached in a release build is ignored, so R8 strips the call site from
     * release (INV-2: the hot path pays nothing in production).
     *
     * @param event the trace event to emit when tracing is active.
     */
    internal fun emitTrace(event: TraceEvent) {
        if (BuildFlags.DEBUG) trace?.invoke(event)
    }

    /** All nodes currently in the tree, in insertion order. */
    public fun allNodes(): List<ShadowNode> = nodes.values.toList()

    /**
     * How many times [id]'s view has been reconciled (built or updated). A
     * `@pure` node whose props are unchanged is never re-reconciled, so its
     * count stays put even as siblings change (§18.10).
     */
    public fun reconcileCount(id: UInt): Int = reconciled[id] ?: 0

    /** Signals [id] reads (R1), for trace/parity inspection. */
    public fun signalDependencies(id: UInt): Set<UInt> = signalDeps[id]?.toSet() ?: emptySet()

    /** Test-only snapshot of the wire-node index, for the staleness invariant test. */
    internal fun debugWireIndex(): Map<UInt, WireNode> = wireIndex

    /** The sequence number of the most recently applied frame (for trace events). */
    public fun lastSeq(): UInt = lastSeq

    /**
     * Seeds a ForEach row's `itemSlot` signal with the element for [nodeId]
     * before a handler dispatch, so the VM reads the correct per-row value
     * (e.g. `remove(task)` removes the tapped row, not the last). Mirrors iOS
     * `reconciler.itemContext` + `graph.write`. No-op if [nodeId] is not inside
     * a ForEach row.
     */
    public fun seedRowContext(nodeId: UInt) {
        val (slot, element) = forEachRowContext[nodeId] ?: return
        (executorRef as? HostExecutor)?.materializationSignals?.write(slot, element)
    }

    /**
     * True when [nodeId] belonged to a ForEach row that has since been
     * destroyed (T-330) and has not been re-created since. Events targeting
     * such ids are stale: the view cannot emit them anymore, and running
     * their closure would act on a stale shared `itemSlot` — mutating the
     * WRONG row (the C12 / FLUX-092 bug class). The executor drops such
     * events instead of dispatching them.
     */
    public fun isStaleForEachRow(nodeId: UInt): Boolean =
        destroyedRowSlots.containsKey(nodeId) && nodeId !in forEachRowContext

    /**
     * The single `Screen` child a `Router` node should render, chosen by the
     * active navigation signal (97, ADR-0045). Returns `null` for a non-router
     * node or a router with no screens. The Android Compose renderer
     * ([dev.flux.app.ShadowTreeRenderer]) uses this to show exactly one screen
     * and to re-render when a `RouterNav.navigate` swaps the visible route — the
     * host side already drives the same query through the frozen adapter's
     * `setChildren`, but the Compose projection must consult it too, otherwise
     * every screen stacks in a column and tapping navigate does nothing.
     */
    public fun activeChildOf(node: ShadowNode): ShadowNode? = if (node.kind == ROUTER_KIND) routerActiveChild(node) else null

    internal fun emitStepEnd() {
        stepCount++
        emitTrace(
            TraceEvent.StepEnd(
                seq = lastSeq,
                i = stepCount,
                built = builtCount,
                updated = updatedCount,
                skippedUnchanged = skippedUnchangedCount,
                skippedPure = skippedPureCount,
                detached = detachedCount,
                propMaterializations = propMaterializations,
            ),
        )
        // Counters are per-script-step (reconcile-trace-format.md goldens assert
        // e.g. `prop_materializations: 2` for a single dispatch), so reset after
        // each step_end. `stepCount` stays monotonic to label the step.
        builtCount = 0u
        updatedCount = 0u
        skippedUnchangedCount = 0u
        skippedPureCount = 0u
        detachedCount = 0u
        propMaterializations = 0u
    }
}
