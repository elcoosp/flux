//  VMCapability.swift
//  Capability and await opcode family of the native Flux VM: `CALL_CAP`
//  (G4 permission gate, FLUX-049; unified sync/async result cells,
//  ADR-0045) and `AWAIT` (ADR-0044 suspend/resume continuation capture).
//
//  Split out of the former monolithic `FluxBytecodeVM.swift` (FLUX-088
//  slice 12). `stepCallCap` is the verbatim arm body shared by the v1
//  `run` and the resumable tail. `stepAwait` is the verbatim resumable
//  arm: v1 handlers never contain `AWAIT` (the former v1 loop fell into
//  its `default` → `invalidDispatch`), and the experimental dispatch
//  table never handled it either, so only the resumable loop calls it.

import Foundation

extension FluxBytecodeVM {
    /// `CALL_CAP`: gate on the granted permission, look the implementation up
    /// in the registry, run it against a boxed copy of the signal store, and
    /// park the returned result-cell id in `resultReg` (ADR-0045).
    static func stepCallCap<S: SignalStore>(
        _ instr: Instruction,
        regs: inout [FluxValue],
        signals: inout S,
        capRegistry: CapabilityRegistry,
        permissions: PermissionChecker
    ) throws -> VMStep {
        let reg = { (r: UInt8) -> FluxValue in regs[Int(r)] }
        let resultReg = instr.u8(0)
        let capID = instr.u32(1)
        let methodID = instr.u16(5)
        let argsReg = instr.u8(7)
        // Permission gate (FLUX-049): a `CALL_CAP` is only resolved when
        // the host has granted the OS permission the capability requires.
        // An unknown capability (requiredPermission == nil) or a denied
        // grant faults as `capabilityDenied` — surfaced as a red banner,
        // never a crash into native code, and never a silent no-op.
        if let required = requiredPermission(capID: capID, methodID: methodID) {
            if !permissions.isGranted(required) {
                throw VmError.capabilityDenied(offset: instr.offset)
            }
        } else {
            throw VmError.capabilityDenied(offset: instr.offset)
        }
        guard let impl = capRegistry.lookup(capID, methodID) else {
            // No registered implementation for this (capId, methodId):
            // the loop below only raises on a *known but invalid* shape,
            // so an unregistered capability is a type error at the call
            // site (the MLP defines no such capability).
            throw VmError.typeMismatch(offset: instr.offset)
        }
        do {
            // The capability signature is `inout any SignalStore`, so box
            // the concrete store only for the duration of the call (R3:
            // the rest of the loop uses `S` directly, avoiding the
            // existential on the hot path), then copy the writes back.
            var boxed: any SignalStore = signals
            let cellId = try impl(capID, methodID, reg(argsReg), &boxed)
            // Audit P3: guard the boxed→concrete downcast instead of
            // trapping on a failed forced cast. A mismatched SignalStore type is a
            // capability-registration bug, surfaced as a VM error.
            guard let typedSignals = boxed as? S else {
                throw VmError.typeMismatch(offset: instr.offset)
            }
            signals = typedSignals
            // Unified sync/async contract (ADR-0045): the impl creates a
            // result cell and returns its signal id; `resultReg` receives that
            // id. A sync method has already written `Ready` into it; an async
            // method has left it `Pending` for the host to resolve later.
            regs[Int(resultReg)] = .int(Int64(cellId))
        } catch let err as VmError {
            throw err
        } catch {
            throw VmError.typeMismatch(offset: instr.offset)
        }
        return .proceed
    }

    /// `AWAIT` (ADR-0044/0045): `futureReg` holds the register containing the
    /// result-cell signal id returned by CALL_CAP. Park only while the cell is
    /// `.pending`; a `.ready` cell continues with its value in `r0` (one
    /// re-entry, no real park); an `.error` cell faults the handler.
    static func stepAwait<S: SignalStore>(
        _ instr: Instruction,
        regs: inout [FluxValue],
        signals: inout S,
        gas: UInt32,
        programBytes: [UInt8]
    ) throws -> VMStep {
        let cellId: UInt32
        switch regs[Int(instr.u8(1))] {
        case .int(let n): cellId = UInt32(truncatingIfNeeded: n)
        default: throw VmError.typeMismatch(offset: instr.offset)
        }
        switch signals.cellState(cellId) {
        case .ready:
            regs[0] = signals.read(cellId) ?? .null
            return .proceed
        case .pending:
            let written = signals.snapshot()
            return .suspend(SuspendState(
                program: programBytes,
                resumeOffset: UInt32(instr.offset) + UInt32(instr.opcode.instructionLen),
                registers: regs,
                gasRemaining: gas,
                signals: written,
                futureReg: instr.u8(1),
                debug: false
            ))
        case .error:
            throw VmError.typeMismatch(offset: instr.offset)
        }
    }
}
