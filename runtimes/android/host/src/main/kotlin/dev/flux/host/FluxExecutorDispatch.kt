package dev.flux.host

import dev.flux.host.shadow.TraceEvent
import dev.flux.host.shadow.reconcileDirty
import dev.flux.host.vm.VmOutcome
import dev.flux.host.wire.toVmValue
import dev.flux.ui.HandlerEvent

/**
 * Event dispatch for [FluxExecutor] (FLUX-088 slice 14): the state root stays in
 * `FluxExecutor.kt`; this module owns the adapter-event → VM path, the dirty-subset
 * reconcile shared by the v1 and resumable dispatch loops (R1 / ADR-0027), the
 * debug-gated trace emission (brittleness 8d) and the VM-fault → [FluxError]
 * mapping (FLUX-075 / ADR-0057).
 */

/**
 * The body of the [dev.flux.ui.FluxExecutor] override: dispatches an adapter
 * [HandlerEvent] into the VM on the reactive dispatcher.
 *
 * Must be called on the reactive dispatcher; the `@MainThread` marker on the
 * façade override is the Android host's mirror of Swift's `@MainActor`. A `Str`
 * payload is interned to the dev server's canonical id (brittleness 4d) via the
 * local string index before the VM runs, so the id that reaches the VM is never a
 * local synthetic hash. The call is fire-and-forget (the adapter does not await
 * the result); the handler's side effects propagate back through later
 * [dev.flux.ui.Props] updates.
 */
internal fun FluxExecutor.dispatchAdapterEvent(event: HandlerEvent) {
    // T-330: an event can outlive its ForEach row (an earlier mutation in
    // the same interaction burst removed it). Dispatching it would run the
    // closure against a stale shared `itemSlot` and mutate the WRONG row —
    // drop it instead: the destroyed view cannot emit events anymore.
    if (shadowTree.isStaleForEachRow(event.nodeId)) return
    // Re-seed the ForEach row's `itemSlot` with the correct per-row element
    // before the VM reads it (FLUX-092). Mirrors iOS `reconciler.itemContext`
    // + `graph.write(ctx.slot, ctx.element)` done inside the Task dispatch.
    shadowTree.seedRowContext(event.nodeId)
    when (val payload = event.payload) {
        is dev.flux.ui.FluxValue.Str ->
            dispatch(event.handlerId, dev.flux.host.vm.FluxValue.StrVal(internStringSync(payload.value)))
        else -> {
            val vm = payload?.toVmValue(stringIndex) ?: dev.flux.host.vm.FluxValue.NullVal
            dispatch(event.handlerId, vm)
        }
    }
}

/**
 * Reconciles the dirty subset of the shadow tree after a handler wrote [outcome]'s
 * signals (R1 / ADR-0027): only `dependents[S]` are re-materialised, never the whole
 * tree. Shared by the v1 dispatch and the resumable dispatch loop.
 */
internal fun FluxExecutor.reconcile(outcome: VmOutcome) {
    val seq = shadowTree.lastSeq()
    val written = outcome.signals.map { it.first }.toSet()
    trace(seq) { TraceEvent.Dispatch(seq = seq, handler = 0u) }
    trace(seq) { TraceEvent.Signals(seq = seq, ids = written.sortedBy { it }) }
    if (written.isNotEmpty()) {
        shadowTree.reconcileDirty(shadowTree.rootNode?.id ?: 0u, written)
        onTreeChanged?.invoke()
    } else {
        trace(seq) { TraceEvent.Dirty(seq = seq, ids = emptyList()) }
        shadowTree.emitStepEnd()
    }
}

/**
 * Emits [event] only under [BuildFlags.DEBUG] (brittleness 8d). A sink attached
 * in a release build is ignored, so R8 strips the whole call site from release.
 *
 * @param seq the frame sequence number the event belongs to.
 * @param event the trace event factory, evaluated lazily only when emitted.
 */
internal fun FluxExecutor.trace(
    seq: UInt,
    event: () -> TraceEvent,
) {
    if (BuildFlags.DEBUG) {
        shadowTree.trace?.invoke(event())
    }
}

/**
 * Builds a [FluxError] for a VM fault, mapping [handlerId] to its wire
 * `ClosureRef` (span + ADR-0057 excerpt) so the fault points at `.flux`
 * source. The excerpt already carries the resolved-path-free `path:line:col`
 * + snippet; we resolve the file id against the retained frame files when only
 * a bare span is available. Degrades to a span-less message when the handler
 * is unknown.
 */
internal fun FluxExecutor.vmFaultError(
    handlerId: UInt,
    kind: dev.flux.host.vm.VmErrorKind,
    offset: UInt,
): FluxError {
    val ref = handlerRefs[handlerId]
    val span = ref?.span?.let { SourceSpan(it.fileId, it.start, it.end) }
    val excerpt =
        ref?.excerpt?.let { ex ->
            val path = files.firstOrNull { f -> f.fileId == ex.fileId }?.path ?: "file ${ex.fileId}"
            FluxErrorExcerpt(path = path, line = ex.line.toUInt(), col = ex.col.toUInt(), snippet = ex.snippet)
        }
    val hint = ref?.excerpt?.snippet?.let { " — at: $it" } ?: " @byte $offset"
    return FluxError(
        kind = FluxErrorKind.VM,
        message = "${kind.name} during handler #$handlerId$hint",
        span = span,
        excerpt = excerpt,
    )
}
