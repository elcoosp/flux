//  FluxExecutorDebug.swift
//  DevTools execution-control glue for the executor (FLUX-062): the host-side
//  consumer of the `0x11` `DebugCommand` frames (ADR-0039) — routing the
//  debugger's commands into the VM execution gate, parking the debug-suspended
//  continuations the resumable loop returns, and emitting the ADR-0042
//  base-state snapshot a `requestSnapshot` asks for through the existing
//  telemetry path. The state root lives in `FluxExecutor.swift`; the resumable
//  driver lives in `FluxExecutorDispatch.swift`.
//
//  Release impact is zero: every entry point short-circuits on
//  `fluxDebugGate.enabled`, which stays `false` until a decoded command
//  arrives (the `fluxDevtoolsSink` cost model, ADR-0040).

import Foundation

extension FluxExecutor {
    /// Whether `bytes` carries the `0x11` command kind in its header
    /// (Appendix D §D.1: kind at offset 5).
    public func isDebugCommandFrame(_ bytes: [UInt8]) -> Bool {
        bytes.count >= 6 && bytes[5] == FrameKind.debugCommandByte
    }

    /// Decodes a raw `0x11` frame and applies it to the VM execution gate. A
    /// malformed command surfaces as a `FluxError` banner (same contract as a
    /// malformed tree frame) instead of throwing through the transport.
    ///
    /// `requestSnapshot` is answered HERE (this executor owns the signal
    /// graph): the ADR-0042 base-state emission through the existing telemetry
    /// path, so the DevTools time-travel store gains a fresh replay base
    /// without any new wire variant.
    ///
    /// Must be called on the main actor (the executor's confinement).
    public func applyDebugCommand(_ bytes: [UInt8]) {
        let frame: DebugCommandFrame
        do {
            frame = try FrameDeserializer.decodeDebugCommand(bytes)
        } catch let err as WireError {
            lastError = VmError(kind: .invalidDispatch, offset: 0)
            onError?(FluxError(message: "\(err)", kind: .wire, span: nil))
            return
        } catch {
            lastError = VmError(kind: .invalidDispatch, offset: 0)
            onError?(FluxError(message: "\(error)", kind: .wire, span: nil))
            return
        }
        if frame.command == .requestSnapshot {
            emitStateSnapshot()
            return
        }
        fluxDebugGate.apply(frame.command)
    }

    /// Parks a debug-suspended continuation under `fluxDebugGate`: `resume` (or
    /// the one-instruction `step`) drains it back onto the main actor. The
    /// closure captures `self` weakly — an executor deallocated while paused
    /// simply drops its continuation instead of resurrecting it.
    func parkDebugContinuation(state: SuspendState) {
        fluxDebugGate.park { [weak self] in
            guard let self else { return }
            Task { @MainActor in
                await self.resumeDebugContinuation(state)
            }
        }
    }

    /// Re-enters a parked debug continuation: resumes `state` with its captured
    /// `r0` (so a pause freezes the register file bit-for-bit) and drives the
    /// result to `HALT`, re-parking on the next pause/step/breakpoint boundary
    /// and settling any real `AWAIT` the debugged run reaches through the
    /// executor's async resolver (ADR-0045).
    ///
    /// Must run on the main actor (see `parkDebugContinuation`).
    func resumeDebugContinuation(_ state: SuspendState) async {
        var store = graph
        var current = FluxBytecodeVM.resume(
            state,
            signals: &store,
            value: state.registers[0],
            stringTable: table,
            capRegistry: capRegistry,
            permissions: permissionChecker
        )
        while true {
            switch current {
            case let .success(.halt(outcome)):
                graph = store
                foldAndReconcile(outcome)
                return
            case let .success(.suspended(suspended)) where suspended.debug:
                parkDebugContinuation(state: suspended)
                graph = store
                return
            case let .success(.suspended(suspended)):
                current = await settleAwait(suspended, store: &store)
            case let .failure(err):
                graph = store
                lastError = err
                onError?(FluxError(message: "\(err)", kind: .vm, span: nil))
                return
            }
        }
    }

    /// Settles the result cell an `AWAIT` parked on and re-enters the
    /// continuation (the `runHandlerAsync` bridge arm, ADR-0045): `ready` cells
    /// reuse the settled value, `pending` cells resolve through
    /// `asyncResolver`, `error` cells resume with `null`.
    private func settleAwait(
        _ state: SuspendState,
        store: inout SignalGraph
    ) async -> Result<RunResult, VmError> {
        let cellId: UInt32
        if case let .int(id) = state.registers[Int(state.futureReg)] {
            cellId = UInt32(id)
        } else {
            return .failure(VmError(kind: .typeMismatch, offset: Int(state.resumeOffset)))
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
        return FluxBytecodeVM.resume(
            state,
            signals: &store,
            value: resolved,
            stringTable: table,
            capRegistry: capRegistry,
            permissions: permissionChecker
        )
    }

    /// Folds a halted continuation's writes into the graph and reconciles the
    /// dirty subset — the tail of `processDispatch`, shared by the debug-resume
    /// path (audit D7 flush order).
    private func foldAndReconcile(_ outcome: VmOutcome) {
        let written = outcome.signals
        for (id, value) in written { graph.write(id, value) }
        graph.flush()
        let dirty = Set(written.map { $0.0 })
        if !dirty.isEmpty, let rootId = currentRootId {
            lastReconcile = reconciler.reconcileDirty(rootId: rootId, signalIds: dirty)
        } else {
            lastReconcile = ReconcileReport()
        }
        onTreeChanged?()
    }

    /// Re-emits the current signal cells as `signalWrite` telemetry (old value
    /// `null` → current) — the ADR-0042 "base-state snapshot through the
    /// existing telemetry path" a `requestSnapshot` command asks for. The
    /// DevTools time-travel store replays them onto a fresh base without any
    /// new wire variant. Inert when no telemetry sink is attached (release).
    public func emitStateSnapshot() {
        guard fluxDevtoolsSink != nil else { return }
        for (id, value) in graph.snapshot() {
            fluxDevtoolsSink?.emit(TelemetryEvent.signalWrite(
                signalId: id,
                oldValue: .null,
                newValue: value,
                triggeredEffectIds: []
            ))
        }
    }
}
