//  FluxExecutorDispatch.swift
//  The VM evaluation core for the executor (FLUX-088 slice 41): the
//  synchronous v1 evaluation (`evaluate`) and the resumable async driver
//  (`runHandlerAsync`, ADR-0044). The executor state root lives in
//  `FluxExecutor.swift`; the event entry points that call these live in
//  `FluxExecutorEvents.swift`.

import Foundation

extension FluxExecutor {
    /// Evaluates a pre-decoded instruction stream against the live graph and
    /// returns the outcome (or the `VmError` that faulted). Does NOT reconcile —
    /// shared by both event dispatch and lifecycle hooks. Uses the concrete
    /// `SignalGraph` by reference (R3) so the dispatch hot path never boxes it into
    /// an `any SignalStore` existential. The VM interns derived strings (a
    /// `STR_CONCAT` result or a `TO_STRING` rendering) *locally* into the shared
    /// `MaterializationStringTable` it is passed (brittleness 4c), mirroring the
    /// Android host — no round-trip to the dev server — so the evaluation itself
    /// is fully synchronous.
    func evaluate(
        instructions: [Instruction],
        payload: FluxValue
    ) -> (outcome: VmOutcome?, error: VmError?) {
        var store = graph
        do {
            let outcome = try FluxBytecodeVM.run(
                instructions,
                signals: &store,
                payload: payload,
                stringTable: table,
                capRegistry: self.capRegistry,
                permissions: permissionChecker
            )
            return (outcome, nil)
        } catch let err as VmError {
            return (nil, err)
        } catch {
            // Should be unreachable: run only throws VmError.
            return (nil, VmError(kind: .invalidDispatch, offset: 0))
        }
    }

    /// Runs a handler with resumable semantics, driving every `AWAIT` to completion
    /// (ADR-0044, MLP v2 async).
    ///
    /// Unlike `evaluate` (which runs the v1 non-suspending VM), this uses
    /// `FluxBytecodeVM.runResumable` and loops: on each `Suspended` continuation it
    /// reads the future handle from `state.futureReg`, asks `asyncResolver` to settle
    /// it (real async work), then `resume`s the handler with the value in `r0`. The
    /// loop terminates at `HALT`. Does NOT reconcile — the caller folds signals and
    /// reconciles, exactly like the v1 `dispatch` path.
    ///
    /// - Returns: the final `VmOutcome`, or the `VmError` that faulted.
    func runHandlerAsync(
        bytecode: [UInt8],
        decoded: [Instruction]?,
        payload: FluxValue
    ) async -> (outcome: VmOutcome?, error: VmError?) {
        var store = graph
        // Use the registration-time decoded cache (R3) when present; otherwise
        // fall back to the raw-bytecode path (which also handles decode errors
        // the same way `dispatch(bytecode:)` does). This avoids re-decoding the
        // handler on every tap (dispatch hot path).
        var current: Result<RunResult, VmError>
        if let program = decoded {
            current = FluxBytecodeVM.runResumable(
                program,
                signals: &store,
                payload: payload,
                stringTable: table,
                capRegistry: self.capRegistry,
                permissions: permissionChecker,
                programBytes: bytecode
            )
        } else {
            current = FluxBytecodeVM.runResumable(
                bytecode,
                signals: &store,
                payload: payload,
                stringTable: table,
                capRegistry: self.capRegistry,
                permissions: permissionChecker
            )
        }
        while true {
            switch current {
            case let .success(.halt(outcome)):
                graph = store
                return (outcome, nil)
            case let .success(.suspended(state)) where state.debug:
                // DevTools pause/step/breakpoint boundary (FLUX-062): park it
                // locally — no future to resolve, no AwaitSuspend frame — and
                // end this dispatch; `resume`/`step` re-enter it from the gate.
                parkDebugContinuation(state: state)
                graph = store
                return (nil, nil)
            case let .success(.suspended(state)):
                // Unified sync/async bridge (ADR-0045): `futureReg` holds the
                // result-cell id returned by `CALL_CAP`. If the cell is `ready`
                // (sync cap) its value is already settled; if `pending` (async
                // cap) the executor resolves the real future through `asyncResolver`,
                // settles the cell, then resumes. `error` cells resolve to `null`.
                let cellId: UInt32
                if case let .int(id) = state.registers[Int(state.futureReg)] {
                    cellId = UInt32(id)
                } else {
                    return (nil, VmError(kind: .typeMismatch, offset: Int(state.resumeOffset)))
                }
                let resolved: FluxValue
                switch store.cellState(cellId) {
                case .ready:
                    resolved = store.read(cellId) ?? .null
                case .pending:
                    let settled = await asyncResolver.resolve(.int(Int64(cellId)))
                    store.resolveCell(cellId, settled)
                    resolved = settled
                case .error:
                    resolved = .null
                }
                current = FluxBytecodeVM.resume(
                    state,
                    signals: &store,
                    value: resolved,
                    stringTable: table,
                    capRegistry: self.capRegistry,
                    permissions: permissionChecker
                )
            case let .failure(err):
                return (nil, err)
            }
        }
    }
}
