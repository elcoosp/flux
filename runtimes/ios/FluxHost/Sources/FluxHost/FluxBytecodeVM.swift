//  FluxBytecodeVM.swift
//  Native Swift implementation of the Flux VM (Appendix E) — facade and the
//  v1 (non-resumable) entry points.
//
//  This interpreter is a behavioral mirror of `flux-vm-ref` (the Rust oracles,
//  FLUX-005): the two implementations must produce identical observable state on
//  every golden ISA vector under `/tests/isa-vectors/`. The semantics here
//  incorporate the resolutions in ADR-0021 (HALT is free; r15 decrements as
//  instructions run), ADR-0023 (integer DIV/MOD by zero raises `DivByZero`;
//  float DIV by zero is IEEE ±inf) and ADR-0024 (`GET_FIELD` on `Null` raises
//  `NullDereference`, other non-records raise `TypeMismatch`).
//
//  Split out of the former monolithic `FluxBytecodeVM.swift` (FLUX-088
//  slice 12): the program-context types live in `VMProgramTypes.swift`, the
//  resumable v2 entry points in `VMResume.swift`, the experimental dispatch
//  table in `VMDispatchTable.swift`, the per-opcode-family steppers in
//  `VMStepDispatch.swift` + `VMOps*.swift` + `VMCapability.swift`, and the
//  shared value helpers in `VMHelpers.swift`. The loop bodies are verbatim
//  apart from the arm groups they now delegate.

import Foundation

/// The native Flux bytecode VM.
enum FluxBytecodeVM {
    /// The handler entry gas budget (Appendix E §E.3).
    static let entryGas: UInt32 = 100_000

    /// The per-dispatch allocation budget in bytes (§NFR-SEC-003 / ADR-0015).
    /// A closure may allocate at most this many bytes across `ALLOC_RECORD` /
    /// `ALLOC_LIST` / `LIST_PUSH` before the VM raises `MemoryExhausted`. This
    /// bounds runaway handlers so a single bad closure cannot exhaust device
    /// memory. 16 MiB per handler invocation.
    static let allocationBudget: UInt64 = 16_000_000

    /// Runs `bytecode` to completion against `signals`, with `payload` in `r0`.
    ///
    /// - Parameters:
    ///   - stringTable: resolves the interned `StringId`s referenced by
    ///     `STR_LEN` / `STR_CONCAT` (Appendix E §E.1). Defaults to an empty
    ///     table, which yields `MemoryExhausted`-free but unresolved strings.
    ///   - capRegistry: routes `CALL_CAP` (capability) invocations by
    ///     `(capId, methodId)` to native/dev implementations (G4). Defaults to
    ///     the `CapabilityRegistry.dev` placeholder table.
    /// - Throws: a `VmError` when the handler faults (gas exhaustion, memory
    ///   exhaustion, bad dispatch, type error, out-of-bounds access, null
    ///   dereference, or division by zero).
    /// Runs `bytecode` to completion against `signals`, with `payload` in `r0`.
    ///
    /// Generic over `S: SignalStore` so the host can pass its concrete signal
    /// graph by reference and avoid re-boxing into an `any SignalStore` existential
    /// on the dispatch hot path (R3 / Perf review). Decodes the bytecode then runs
    /// the already-decoded instruction stream.
    static func run<S: SignalStore>(
        _ bytecode: [UInt8],
        signals: inout S,
        payload: FluxValue,
        stringTable: any StringResolver = EmptyStringTable(),
        capRegistry: CapabilityRegistry = .dev,
        permissions: PermissionChecker = AllowAllPermissionChecker()
    ) throws -> VmOutcome {
        let program = try Instruction.decode(bytecode)
        return try run(program, signals: &signals, payload: payload, stringTable: stringTable, capRegistry: capRegistry, permissions: permissions)
    }

    /// Runs an already-decoded instruction stream (R3). The executor caches the
    /// `[Instruction]` per handler at registration time and reuses it across
    /// dispatches, so this is the hot path that avoids re-decoding every tap.
    static func run<S: SignalStore>(
        _ program: [Instruction],
        signals: inout S,
        payload: FluxValue,
        stringTable: any StringResolver = EmptyStringTable(),
        capRegistry: CapabilityRegistry = .dev,
        permissions: PermissionChecker = AllowAllPermissionChecker()
    ) throws -> VmOutcome {
        let offsets = program.map { $0.offset }
        var regs = [FluxValue](repeating: .null, count: 16)
        regs[0] = payload
        var gas = entryGas
        regs[15] = .int(Int64(gas))
        // Running allocation counter, checked against `allocationBudget`.
        var allocated: UInt64 = 0
        // Bind the string table to a `var` so `STR_CONCAT` can intern new text.
        var stringTable = stringTable
        var ip = 0

        while ip < program.count {
            let instr = program[ip]
            let op = instr.opcode
            if op == .halt { break }
            if gas == 0 {
                throw VmError.gasExhausted(offset: instr.offset)
            }
            gas -= 1
            // Mirror the live gas budget into r15 (Appendix E §E.3; ADR-0021).
            regs[15] = .int(Int64(gas))
            let nextIP = ip + 1

            switch op {
            case .halt:
                break

            case .await:
                // v1 handlers never emit `AWAIT`; treat any unassigned opcode as
                // a malformed program (ADR-0044). v2 async runs through `execTailWith`.
                throw VmError.invalidDispatch(offset: instr.offset)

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
                // `.suspend` is unreachable here: only `stepAwait` (resumable
                // loop) constructs it, and `AWAIT` never reaches this arm.
            }

            ip = nextIP
            // Audit H11: per-instruction telemetry only in DEBUG.
            #if DEBUG
            fluxDevtoolsEmit(.vmStep(bytecodeOffset: UInt32(instr.offset), opcode: instr.opcode.rawValue, registers: regs, gasRemaining: gas))
            #endif
        }

        return VmOutcome(
            signals: signals.snapshot(),
            registers: regs,
            gasUsed: entryGas - gas
        )
    }
}
