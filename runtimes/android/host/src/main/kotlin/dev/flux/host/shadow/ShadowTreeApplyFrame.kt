package dev.flux.host.shadow

import dev.flux.host.StringTableEntry
import dev.flux.host.FluxExecutor as HostExecutor
import dev.flux.ui.FluxExecutor
import dev.flux.host.wire.FluxFrame
import dev.flux.host.wire.WireNode

/**
 * Frame application for [ShadowTree] (FLUX-088 split): full-tree `Init` frames
 * and delta patch batches. The state root stays in `ShadowTree.kt`; this file
 * owns the frame-sequence semantics (string-table merging, thunk-blob slicing,
 * handler→node joins, whole-tree rebuild detection).
 */

/**
 * Applies a decoded [frame] to the tree, creating/updating/removing nodes
 * and reconciling children. Full-tree frames replace the root; delta frames
 * replay their patches. Returns the resulting root (when present).
 */
public fun ShadowTree.applyFrame(
    frame: FluxFrame,
    executor: FluxExecutor,
): ShadowNode? {
    executorRef = executor
    lastSeq = frame.seq
    // Frame-scoped derived-id maps: every entry is keyed by a ForEach-row
    // derived id (never a real server node id), populated during THIS
    // frame's reconcile. Stale entries from a previous frame are dead
    // weight (their row ids no longer resolve) and would otherwise grow
    // unbounded across a long editing session — one entry per (row,
    // template-node) per ForEach per frame. Cleared here because
    // `reconcileForEach` re-populates them on demand within this frame.
    signalMetaOverride.clear()
    expandedIndex.clear()
    if (frame.strings.isNotEmpty()) {
        // String literals live in a SEPARATE id space from `ComponentId`s
        // (a StringId and a ComponentId can share a numeric value, §D.9).
        // They feed only the string resolver — feeding them to the adapter
        // registry would overwrite a component-name binding at the same id
        // and break resolution (e.g. a literal at id 2 clobbering the
        // "Column" component, surfacing as
        // `no adapter registered for component 2`). A Delta frame carries
        // only its changed strings, so merge rather than replace to keep
        // strings from earlier frames resolvable.
        val merged = HashMap(stringLookupTable)
        for ((id, text) in frame.strings) merged[id] = text
        stringLookupTable = merged
        stringLookup = { id -> merged[id] }
    }
    // Appendix D §D.9: the Init frame's `component_names` section binds each
    // `ComponentId` to its adapter name. These are a SEPARATE id space from
    // the string literals in `frame.strings` and must not leak into the
    // string resolver (a ComponentId and a StringId can share a numeric
    // value). Feed them only to the registry, and only when the frame
    // actually carries them — a Delta without `componentNames` must keep the
    // registrations established by the Init frame, or every component loses
    // its adapter after the first edit.
    if (frame.componentNames.isNotEmpty()) {
        registry = registry.withEntries(frame.componentNames.map { StringTableEntry(it.id, it.text) })
    }
    applyFrameSignalMeta(frame)
    if (frame.fullTree && frame.root != null) {
        return applyFrameFullTree(frame, executor)
    }
    return applyFramePatches(frame, executor)
}

/**
 * ADR-0027 (FA-IRWIRE): cache the per-node signal metadata and slice each
 * prop-thunk's bytecode from the shared handler blob so dirty reconciles can
 * re-materialise dynamic props without a full frame. Also joins the frame's
 * handler ids (stable across edits) to each node's prop-thunk (identified by
 * its content hash) so a state-preserving Handler patch can find the node to
 * re-materialise (FR hot-reload).
 */
private fun ShadowTree.applyFrameSignalMeta(frame: FluxFrame) {
    // Hot-reload (Delta) frames only carry `signalMeta` when their flags set
    // FLAG_NODE_HAS_SIGNAL_DEPS; a Delta without it must NOT wipe the thunk
    // table, or interpolation breaks permanently after the first edit.
    signalMeta = if (!frame.fullTree && frame.signalMeta.isEmpty()) signalMeta else frame.signalMeta
    // Thunk bytecode is resolved by content hash from the frame's handler
    // table — every host slices the shared blob per-handler at the handler's
    // own `ClosureRef` offset, then keys the result by hash (parity contract,
    // Appendix F; mirrors `ShadowTreeReconciler.materializeProps` on iOS). We
    // deliberately do NOT slice by `signalMeta.thunk.bytecodeOffset`: that
    // would re-introduce offset-based resolution and diverge from iOS, which
    // ignores the offset entirely and looks up by hash. The prop-thunk lives
    // in the shared blob alongside the handlers, so it is reachable through
    // the same handler table keyed by its content hash.
    val blob = frame.bytecodeBlob
    val thunks = LinkedHashMap<ULong, ByteArray>()
    if (blob != null && blob.len > 0) {
        for (handler in frame.handlers) {
            val ref = handler.closure
            val start = ref.bytecodeOffset.toInt()
            val len = ref.bytecodeLen.toInt()
            val absStart = blob.offset + start
            if (start >= 0 && len > 0 && absStart + len <= blob.data.size) {
                thunks[thunkKey(ref.hash)] = blob.data.copyOfRange(absStart, absStart + len)
            }
        }
    }
    thunkBlobs = thunks
    joinHandlerIdsToNodes(frame)
}

/**
 * Joins the frame's handler ids (stable across edits) to each node's
 * prop-thunk (identified by its content hash) so a state-preserving Handler
 * patch can find the node to re-materialise. The delta frame carries both
 * `handlers` (id → hash) and `signalMeta` (node → thunk hash), which are
 * connected here.
 */
private fun ShadowTree.joinHandlerIdsToNodes(frame: FluxFrame) {
    val handlerHashToId = LinkedHashMap<ULong, UInt>()
    for (h in frame.handlers) handlerHashToId[thunkKey(h.closure.hash)] = h.handlerId
    val map = mutableMapOf<UInt, UInt>()
    for ((nid, meta) in frame.signalMeta) {
        val thunk = meta.thunk ?: continue
        val hid = handlerHashToId[thunkKey(thunk.hash)] ?: continue
        map[hid] = nid
    }
    // Merge (don't replace): a Delta frame carries its own `handlers` +
    // `signalMeta` and must refresh the reverse map, but a Delta that only
    // ships a `Handler` patch (no structural change) has an empty
    // `signalMeta`, so a straight assignment would wipe the map the Init
    // frame built — and `applyPatch(.handler)` would then never find its
    // node to re-materialise (FR hot-reload; mirrors the iOS fix).
    //
    // Stale entries are pruned below (once `nodes` is fully repopulated for
    // this frame) so the map cannot grow across an editing session — one
    // entry per unique handler id ever seen would otherwise persist forever.
    for ((hid, nid) in map) thunkHandlerToNode[hid] = nid
}

/** The full-tree (`Init`) path: replace the root wholesale (T9/T-330 order). */
private fun ShadowTree.applyFrameFullTree(
    frame: FluxFrame,
    executor: FluxExecutor,
): ShadowNode? {
    val frameRoot = frame.root ?: return root
    val index = LinkedHashMap<UInt, WireNode>()
    index[frameRoot.id] = frameRoot
    for (n in frame.extraNodes) index[n.id] = n
    wireIndex = index
    emitTrace(
        TraceEvent.Frame(
            seq = frame.seq,
            full = true,
            root = frameRoot.id,
            nodes = (1u + frame.extraNodes.size.toUInt()),
            patches = 0u,
        ),
    )
    // T9: tear down the prior subtree BEFORE building the replacement,
    // so stale views are released and no index entry survives (which
    // would phantom-dirty). T-330: the teardown must also precede the
    // build — a fullTree re-apply reuses the same derived ForEach row
    // ids, so destroying after the build would prune the row context
    // the new tree just registered (live rows would tap into a stale
    // `itemSlot`).
    root?.let { destroySubtree(it) }
    val built = build(frameRoot, index, executor, depth = 0u)
    root = built
    nodes.clear()
    parents.clear()
    collect(built)
    thunkHandlerToNode.entries.removeIf { it.value !in nodes }
    emitStepEnd()
    return built
}

/**
 * The delta path: detect the whole-tree Remove+Insert hot-reload pattern and
 * rebuild from the merged index in one pass, or replay the patches
 * sequentially (FLUX-019).
 */
private fun ShadowTree.applyFramePatches(
    frame: FluxFrame,
    executor: FluxExecutor,
): ShadowNode? {
    emitTrace(
        TraceEvent.Frame(
            seq = frame.seq,
            full = false,
            root = null,
            nodes = 0u,
            patches = frame.patches.size.toUInt(),
        ),
    )
    // Node ids are not stable across edits (they derive from byte-accurate
    // source spans), so a text edit shifts every id and the differ emits a
    // `Replace` of the *whole* subtree rather than a minimal `.handler`
    // patch. Each such `Replace` carries its `WireNode` inline, but with
    // child *id references* (not inline subtrees), and a whole-tree replace
    // arrives as several `Replace` patches (root + every descendant). Build a
    // single merged index of every `Replace`/`Insert` node in this frame so a
    // replaced root can resolve its children through the index instead of a
    // one-node map (which dropped children and left empty shells — blank
    // screen on hot reload, FLUX-019). When the replaced id is the current
    // root, reassign `root` so the renderer mounts the new tree.
    val patchIndex = LinkedHashMap<UInt, WireNode>()
    for (patch in frame.patches) {
        when (patch.tag.toInt()) {
            0x01, 0x03 -> patch.node?.let { patchIndex[it.id] = it }
        }
    }
    // A source edit shifts every node id (ids derive from byte-accurate
    // spans), so the differ emits `Remove` patches for the entire old tree
    // followed by `Insert` patches for the new one. Applying those
    // sequentially tears the old root down first, so every `Insert` finds
    // its parent already removed and silently no-ops — the tree goes
    // empty/stale and the UI never reflects the edit (hot-reload
    // regression, FLUX-019). Detect that whole-tree pattern and rebuild
    // from the merged `patchIndex` in one pass instead, mirroring the
    // `Replace`-root path.
    val oldRootId = root?.id
    val oldRootRemoved =
        oldRootId != null &&
            frame.patches.any { it.tag.toInt() == 0x04 && it.id == oldRootId }
    val newRootInserted =
        patchIndex.keys.any { candidate ->
            patchIndex.values.none { childIdList(it).contains(candidate) }
        }
    if (oldRootRemoved && newRootInserted) {
        rebuildFromPatchIndex(patchIndex, executor)
        refreshWireIndex(patchIndex)
        emitTrace(
            TraceEvent.Frame(
                seq = frame.seq,
                full = false,
                root = root?.id,
                nodes = nodes.size.toUInt(),
                patches = frame.patches.size.toUInt(),
            ),
        )
        emitStepEnd()
        return root
    }
    if (frame.patches.isNotEmpty()) {
        for (patch in frame.patches) applyPatch(patch, patchIndex, executor)
        // Refresh `wireIndex` to reflect the post-patch node set. `nodes`
        // holds the authoritative live ids after any frame; `wireIndex` is
        // the wire-node mirror `reconcileForEach` reads for template and
        // descendant lookups. Prune ids no longer live and merge this
        // frame's new nodes. Without this, a Delta that replaced the tree
        // would leave `wireIndex` pointing at the previous frame's ids and
        // `reconcileForEach` would build rows from stale wire nodes
        // (hot-reload blank-list bug on Android).
        refreshWireIndex(patchIndex)
        emitTrace(TraceEvent.ApplyPatch(seq = frame.seq, patches = frame.patches.size.toUInt()))
        emitStepEnd()
    }
    return root
}

/** Prunes dead ids from `wireIndex` and merges this frame's new nodes into it. */
private fun ShadowTree.refreshWireIndex(patchIndex: Map<UInt, WireNode>) {
    val live = nodes.keys
    wireIndex = wireIndex.filterKeys { it in live } + patchIndex.filterKeys { it in live }
}

/**
 * Rebuilds the entire tree from a merged index of `Replace`/`Insert` nodes
 * (the whole-subtree hot-reload pattern where node ids are unstable across
 * edits). Finds the new root — the node not referenced as a child of any
 * other node in the index — builds it and its descendants recursively
 * through the index, then reassigns [root] and refreshes the [nodes] and
 * [parents] maps. The old tree is destroyed first so no stale node survives
 * the hot reload.
 *
 * This is the `Insert`-based analogue of the `Replace`-root path: both
 * represent a total tree swap, and both must rebuild from the merged index
 * rather than applying `Remove`/`Insert` patches sequentially (which would
 * drop every inserted node once its parent was torn down).
 */
internal fun ShadowTree.rebuildFromPatchIndex(
    patchIndex: Map<UInt, WireNode>,
    executor: FluxExecutor,
) {
    val childIds = patchIndex.values.flatMap { childIdList(it) }.toSet()
    val rootId = patchIndex.keys.firstOrNull { it !in childIds } ?: return
    root?.let { destroySubtree(it) }
    nodes.clear()
    parents.clear()
    val newRoot = build(patchIndex[rootId]!!, patchIndex, executor, depth = 0u)
    root = newRoot
    collect(newRoot)
    thunkHandlerToNode.entries.removeIf { it.value !in nodes }
}

/** Indexes [node] and its descendants into the live `nodes`/`parents` maps. */
internal fun ShadowTree.collect(node: ShadowNode) {
    nodes[node.id] = node
    for (child in node.children) {
        parents[child.id] = node.id
        collect(child)
    }
}
