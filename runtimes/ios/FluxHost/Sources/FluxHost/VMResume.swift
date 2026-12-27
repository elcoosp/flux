//  VMResume.swift
//  Resumable v2 entry points of the native Flux VM (ADR-0044): the
//  `runResumable` family, `resume`, and the shared `execTail` interpreter
//  tail that parks at the first pending `AWAIT` (ADR-0045).
//
//  Split out of the former monolithic `FluxBytecodeVM.swift` (FLUX-088
//  slice 12); the bodies are verbatim apart from the opcode arms the loop
//  now delegates to the per-family steppers (`VMStepDispatch.swift`).

import Foundation

extension FluxBytecodeVM {
    /// Runs `bytecode` with resumable semantics, returning either a final `VmOutcome`
    /// or a `RunResult.suspended` continuation at the first `AWAIT` (ADR-0044).
    ///
    /// This is the v2 entry point for async-capable handlers. The v1 `run` is a thin
    /// wrapper that asserts the handler never suspends; it delegates here and converts a
    /// `suspended` result into the v1 `invalidDispatch` fault so v1 callers see no change.
    ///
    /// The loop mirrors `run` exactly; the only divergence is the `await` case, which
    /// captures the continuation and returns instead of stepping. Keep the two in
    /// lockstep — any opcode added to `run` must also be added here.
    static func runResumable<S: SignalStore>(
        _ bytecode: [UInt8],
        signals: inout S,
        payload: FluxValue,
        stringTable: any StringResolver = EmptyStringTable(),
        capRegistry: CapabilityRegistry = .dev,
        permissions: PermissionChecker = AllowAllPermissionChecker()
    ) -> Result<RunResult, VmError> {
        let program: [Instruction]
        do { program = try Instruction.decode(bytecode) }
        catch let err as VmError { return .failure(err) }
        catch { return .failure(.invalidDispatch(offset: 0)) }
        return execTail(program, signals: &signals, startOffset: 0, payload: payload,
                        stringTable: stringTable, capRegistry: capRegistry, permissions: permissions, programBytes: bytecode)
    }

    /// Runs an already-decoded instruction stream with resumable semantics (R3).
    ///
    /// The executor caches `[Instruction]` per handler at registration
    /// (`registerHandler`); the async dispatch hot path (`FluxExecutor.runHandlerAsync`)
    /// passes that cache here so a tap never re-decodes bytecode it already decoded
    /// once. `programBytes` is the raw bytecode, retained in the suspend state so a
    /// later `AWAIT`/`resume` can re-enter correctly. Behavior is identical to
    /// `runResumable(_ bytecode:)` for a decoded program that matches `programBytes`.
    static func runResumable<S: SignalStore>(
        _ program: [Instruction],
        signals: inout S,
        payload: FluxValue,
        stringTable: any StringResolver = EmptyStringTable(),
        capRegistry: CapabilityRegistry = .dev,
        permissions: PermissionChecker = AllowAllPermissionChecker(),
        programBytes: [UInt8]
    ) -> Result<RunResult, VmError> {
        let offsets = program.map { $0.offset }
        return execTail(program, signals: &signals, startOffset: 0, payload: payload,
                        stringTable: stringTable, capRegistry: capRegistry, permissions: permissions, programBytes: programBytes)
    }

    /// Continues a suspended handler (ADR-0044), delivering `value` as the awaited result.
    ///
    /// Replays the captured signal writes, then re-enters the interpreter at
    /// `state.resumeOffset` with `value` placed in `r0`.
    static func resume<S: SignalStore>(
        _ state: SuspendState,
        signals: inout S,
        value: FluxValue,
        stringTable: any StringResolver = EmptyStringTable(),
        capRegistry: CapabilityRegistry = .dev,
        permissions: PermissionChecker = AllowAllPermissionChecker()
    ) -> Result<RunResult, VmError> {
        for (id, v) in state.signals { signals.write(id, v) }
        let program: [Instruction]
        do { program = try Instruction.decode(state.program) }
        catch let err as VmError { return .failure(err) }
        catch { return .failure(.invalidDispatch(offset: 0)) }
        var regs = state.registers
        regs[0] = value
        // `execTail` takes the register file by value; rebuild via a `runResumable`-style
        // re-entry would clobber the captured regs, so call the shared helper with them.
        return execTailWith(program, signals: &signals, startOffset: Int(state.resumeOffset),
                            registers: regs, gas: state.gasRemaining, payload: value,
                            stringTable: stringTable, capRegistry: capRegistry, permissions: permissions, programBytes: state.program)
    }

    /// Shared interpreter tail used by `run`, `runResumable` and `resume` (ADR-0044).
    ///
    /// Runs from `startOffset` until `HALT` or `AWAIT`. Mirrors the opcode semantics of
    /// `run` exactly; the `await` case returns `RunResult.suspended` with the offset of
    /// the following instruction. `programBytes` is retained in the suspend state so the
    /// executor can resume without retaining the program itself.
    static func execTail<S: SignalStore>(
        _ program: [Instruction],
        signals: inout S,
        startOffset: Int,
        payload: FluxValue,
        stringTable: any StringResolver,
        capRegistry: CapabilityRegistry,
        permissions: PermissionChecker = AllowAllPermissionChecker(),
        programBytes: [UInt8]
    ) -> Result<RunResult, VmError> {
        var regs = [FluxValue](repeating: .null, count: 16)
        regs[0] = payload
        let gas = entryGas
        regs[15] = .int(Int64(gas))
        return execTailWith(program, signals: &signals, startOffset: startOffset,
                             registers: regs, gas: gas, payload: payload,
                             stringTable: stringTable, capRegistry: capRegistry, permissions: permissions, programBytes: programBytes)
    }

    /// Core interpreter tail: runs from `startOffset` with a caller-supplied live
    /// `registers`/`gas` (used by `resume` to restore the captured continuation).
    static func execTailWith<S: SignalStore>(
        _ program: [Instruction],
        signals: inout S,
        startOffset: Int,
        registers: [FluxValue],
        gas: UInt32,
        payload: FluxValue,
        stringTable: any StringResolver,
        capRegistry: CapabilityRegistry,
        permissions: PermissionChecker = AllowAllPermissionChecker(),
        programBytes: [UInt8]
    ) -> Result<RunResult, VmError> {
        let offsets = program.map { $0.offset }
        guard let startIndex = offsets.firstIndex(of: startOffset) else {
            return .failure(.invalidDispatch(offset: startOffset))
        }
        var regs = registers
        var gas = gas
        var allocated: UInt64 = 0
        var stringTable = stringTable
        var ip = startIndex

        do {
        while ip < program.count {
            let instr = program[ip]
            let op = instr.opcode
            if op == .halt { break }
            if gas == 0 { return .failure(.gasExhausted(offset: instr.offset)) }
            gas -= 1
            regs[15] = .int(Int64(gas))
            let nextIP = ip + 1

            switch op {
            case .halt:
                break

            case .await:
                // Unified sync/async bridge (ADR-0045): park while the result
                // cell is `.pending`; a `.ready` cell continues with its value
                // in `r0`; an `.error` cell faults the handler.
                let step = try stepAwait(instr, regs: &regs, signals: &signals, gas: gas, programBytes: programBytes)
                if case let .suspend(state) = step {
                    return .success(.suspended(state))
                }
                // `.ready`: the delivered value is in `r0`; fall through to the
                // `ip` advance and keep executing.

            default:
                let step = try stepInstruction(
                    op, instr,
                    regs: &regs,
                    signals: &signals,
                    nextIP: nextIP,
                    offsets: offsets,
                    gas: gas,
                    stringTable: &stringTable,
                    capRegistry: capRegistry,
                    permissions: permissions,
                    allocated: &allocated
                )
                if case let .jump(target) = step {
                    ip = target
                    continue
                }
                // `.proceed` falls through to the `ip` advance below.
            }
            ip = nextIP
        }
        } catch let err as VmError {
            return .failure(err)
        } catch {
            return .failure(.invalidDispatch(offset: 0))
        }

        return .success(.halt(VmOutcome(
            signals: signals.snapshot(),
            registers: regs,
            gasUsed: entryGas - gas
        )))
    }
}
