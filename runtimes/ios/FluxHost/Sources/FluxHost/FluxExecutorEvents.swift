//  FluxExecutorEvents.swift
//  Event dispatch for the executor (FLUX-088 slice 41): the raw-bytecode and
//  pre-decoded `dispatch` overloads, the kit `FluxEvent` entry point and its
//  async pump (`processDispatch`, audit H9 serialization + dirty-set
//  reconcile R1). The executor state root lives in `FluxExecutor.swift`; the
//  VM evaluation core lives in `FluxExecutorDispatch.swift`.

import Foundation
import OSLog
import FluxUIKit

extension FluxExecutor {
    /// Evaluates a handler closure against the current graph. Mirrors
    /// `flux-vm-ref`: runs the bytecode and folds the written signals back into
    /// the graph. It does NOT re-reconcile — that is driven by the dispatch path
    /// via the dirty-set (R1) so only signal-dependent subtrees are touched.
    ///
    /// This overload decodes `bytecode` on the fly (used by callers/tests that
    /// hold raw bytes, e.g. conformance vectors); the `dispatch(event:)` hot path
    /// uses `dispatch(instructions:payload:)` with the registration-time cache (R3).
    /// - Returns: a `DispatchResult` describing what changed (signals written).
    func dispatch(
        bytecode: [UInt8],
        closure: ClosureRef,
        payload: FluxValue
    ) -> DispatchResult {
        // Audit H5: a corrupt handler must surface, not execute as an empty program.
        guard let instructions = try? Instruction.decode(bytecode) else {
            lastError = VmError(kind: .invalidDispatch, offset: 0)
            let fluxErr = FluxError(
                message: "handler has undecodable bytecode",
                kind: .invalidDispatch,
                span: nil
            )
            onError?(fluxErr)
            return DispatchResult(builtOrUpdated: [], signals: [], error: VmError(kind: .invalidDispatch, offset: 0))
        }
        return dispatch(instructions: instructions, payload: payload)
    }

    /// Evaluates a pre-decoded instruction stream (R3) against the current graph.
    /// - Returns: a `DispatchResult` describing what changed (signals written).
    func dispatch(
        instructions: [Instruction],
        payload: FluxValue
    ) -> DispatchResult {
        let (outcome, error) = evaluate(instructions: instructions, payload: payload)
        guard let outcome else {
            #if DEBUG
            NSLog("[executor] dispatch/evaluate FAILED: \(String(describing: error))")
            #endif
            lastError = error
            return DispatchResult(builtOrUpdated: [], signals: [], error: error)
        }
        // Fold VM-written signals back into the live graph.
        let written = outcome.signals
        for (id, value) in written { graph.write(id, value) }
        return DispatchResult(
            builtOrUpdated: [],
            signals: written,
            error: nil
        )
    }

    /// `FluxExecutor` entry point: evaluate the handler bound to
    /// `event.handlerId` against the current signal graph, then reconcile only the
    /// dirty subset of the tree (Perf R1).
    ///
    /// The event is always delivered on the main actor (the kit's
    /// `HandlerTarget` asserts isolation), so dispatching a handler — which
    /// evaluates bytecode and mutates UIKit views — is safe here. The byte-VM
    /// evaluation is synchronous: the VM interns derived strings locally into the
    /// shared string table (brittleness 4c), never round-tripping to the dev
    /// server. Only the native event payload conversion (`toRuntime`) is `async`,
    /// because it interns event strings through the dev server's `InternString`
    /// RPC; that runs off the synchronous entry point inside a `Task`, so the
    /// kit's `dispatch` call returns immediately and never blocks the UI thread.
    public func dispatch(_ event: FluxEvent) {
        #if DEBUG
        let payloadDesc = event.payload.map { "\($0)" } ?? "nil"
        os_log("handlerId=%@ nodeId=%u payload=%@", log: .default, type: .debug, String(describing: event.handlerId), event.nodeId, payloadDesc)
        #endif
        guard let entry = handlerClosures[event.handlerId] else {
            lastError = VmError(kind: .invalidDispatch, offset: 0)
            lastReconcile = ReconcileReport()
            return
        }
        // T-330: an event can outlive its ForEach row (an earlier mutation in
        // the same interaction burst removed it). Dispatching it would run the
        // handler against a stale shared `itemSlot` and mutate the WRONG row —
        // drop it instead: the destroyed view cannot emit events anymore.
        if reconciler.isStaleForEachRow(event.nodeId) { return }
        // For a handler inside an expanded ForEach row, capture the per-row
        // (slot, element) now (read-only) so the Task can re-seed the shared
        // `itemSlot` before the VM reads it. We must NOT write `graph` here
        // while also capturing `self` for the Task — that trips Swift's
        // exclusivity checker (Fatal access conflict, SIGABRT in 181350.ips).
        // Seeding happens inside the Task before runHandlerAsync.
        let rowContext = reconciler.itemContext(for: event.nodeId)
        currentHandlerId = event.handlerId
        // Audit H9: serialize dispatches — queue event if one is already running.
        if isDispatching {
            pendingEvents.append(event)
            return
        }
        isDispatching = true
        Task { @MainActor in
            await self.processDispatch(event)
            // Process any queued events
            while let next = self.pendingEvents.first {
                self.pendingEvents.removeFirst()
                await self.processDispatch(next)
            }
            self.isDispatching = false
        }
    }

    private func processDispatch(_ event: FluxEvent) async {
        guard let entry = handlerClosures[event.handlerId] else {
            lastError = VmError(kind: .invalidDispatch, offset: 0)
            lastReconcile = ReconcileReport()
            return
        }
        if let ctx = reconciler.itemContext(for: event.nodeId) {
            graph.write(ctx.slot, ctx.element)
        }
        let payload: FluxValue = if let kitPayload = event.payload {
            toRuntime(kitPayload, table: &table)
        } else {
            .null
        }
        let (outcome, error) = await runHandlerAsync(
            bytecode: entry.bytecode,
            decoded: entry.decoded,
            payload: payload
        )
        guard let outcome else {
            lastError = error
            lastReconcile = ReconcileReport()
            onTreeChanged?()
            return
        }
        let written = outcome.signals
        for (id, value) in written { graph.write(id, value) }
        // Audit D7: flush batched writes in id order before reconcile so
        // subscribers (and the reconciler) see the final state.
        graph.flush()
        let dirty = Set(written.map { $0.0 })
        if !dirty.isEmpty, let rootId = currentRootId {
            lastReconcile = reconciler.reconcileDirty(rootId: rootId, signalIds: dirty)
        } else {
            lastReconcile = ReconcileReport()
        }
        onTreeChanged?()
    }
}
