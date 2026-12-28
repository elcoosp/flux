//  VMStepDispatch.swift
//  The FLUX-088 single-instruction dispatcher of the native Flux VM: routes
//  one decoded instruction to its per-opcode-family stepper (the Swift
//  mirror of the Rust oracle's `vm/interp.rs` match and the Kotlin host's
//  `StepDispatch.kt`). Returns `nil` only when `op` is `AWAIT` — the v2-only
//  opcode (ADR-0044) that the resumable tail handles itself and the v1 /
//  dispatch-table paths treat as a dispatch fault — so every other opcode is
//  covered by exactly one family.
//
//  Split out of the former monolithic `FluxBytecodeVM.swift` (FLUX-088
//  slice 12), which carried this switch three times (v1 `run`, the resumable
//  `execTailWith`, and the experimental `runViaDispatchTable`).

import Foundation

extension FluxBytecodeVM {
    /// Executes one non-`AWAIT` instruction, mutating `regs`/`signals` in
    /// place. Faults are thrown as `VmError` and each loop converts them at
    /// its own boundary; taken branches are reported as `.jump`.
    static func stepInstruction<S: SignalStore>(
        _ op: Opcode,
        _ instr: Instruction,
        regs: inout [FluxValue],
        signals: inout S,
        nextIP: Int,
        offsets: [Int],
        gas: UInt32,
        stringTable: inout any StringResolver,
        capRegistry: CapabilityRegistry,
        permissions: PermissionChecker,
        allocated: inout UInt64
    ) throws -> VMStep {
        if let step = try stepDataOps(op, instr, regs: &regs, signals: &signals,
                                      stringTable: &stringTable, capRegistry: capRegistry,
                                      permissions: permissions, allocated: &allocated) {
            return step
        }
        if let step = try stepControlOps(op, instr, regs: &regs, nextIP: nextIP,
                                         offsets: offsets, gas: gas) {
            return step
        }
        // Unreachable: every `Opcode` is covered by exactly one family above
        // (`AWAIT` never enters here — only `stepAwait` in the resumable tail —
        // and `HALT` breaks in the loop shell before the dispatch).
        throw VmError.invalidDispatch(offset: instr.offset)
    }

    /// The data-touching families: signals, arithmetic, comparison/boolean,
    /// string, record/list memory and capability. Returns `nil` for opcodes
    /// outside the family so `stepInstruction` can fall through to
    /// `stepControlOps` (and for `AWAIT`, which only the resumable loop runs).
    private static func stepDataOps<S: SignalStore>(
        _ op: Opcode,
        _ instr: Instruction,
        regs: inout [FluxValue],
        signals: inout S,
        stringTable: inout any StringResolver,
        capRegistry: CapabilityRegistry,
        permissions: PermissionChecker,
        allocated: inout UInt64
    ) throws -> VMStep? {
        switch op {
        case .readSignal, .writeSignal:
            return stepSignalOps(op, instr, regs: &regs, signals: &signals)
        case .addI64, .subI64, .mulI64, .divI64, .modI64:
            return try stepIntArith(op, instr, regs: &regs)
        case .negI64:
            return try stepNegInt(instr, regs: &regs)
        case .addF64, .subF64, .mulF64, .divF64:
            return try stepFloatArith(op, instr, regs: &regs)
        case .negF64:
            return try stepNegFloat(instr, regs: &regs)
        case .eqI64, .ltI64, .gtI64, .lteI64, .gteI64:
            return try stepIntCompare(op, instr, regs: &regs)
        case .eqF64, .ltF64, .gtF64:
            return try stepFloatCompare(op, instr, regs: &regs)
        case .i64ToF64:
            return try stepIntToFloat(instr, regs: &regs)
        case .f64ToI64:
            return try stepFloatToInt(instr, regs: &regs)
        case .andBool, .orBool:
            return try stepBoolLogic(op, instr, regs: &regs)
        case .notBool:
            return try stepNotBool(instr, regs: &regs)
        case .boolEq:
            return try stepBoolEq(instr, regs: &regs)
        case .isNull:
            return stepIsNull(instr, regs: &regs)
        case .recordEq:
            return try stepRecordEq(instr, regs: &regs, allocated: &allocated)
        case .strIntern, .strEq, .strLen, .strConcat, .toString:
            return try stepStringOps(op, instr, regs: &regs, stringTable: &stringTable, allocated: &allocated)
        case .allocRecord, .getField, .setField:
            return try stepRecordOps(op, instr, regs: &regs, allocated: &allocated)
        case .allocList, .listPush, .listGet, .listLen:
            return try stepListOps(op, instr, regs: &regs, allocated: &allocated)
        case .listConcat:
            return try stepListOps(op, instr, regs: &regs, allocated: &allocated)
        case .listInsert, .listRemove:
            return try stepListInsertRemove(op, instr, regs: &regs, allocated: &allocated)
        case .listClear, .listRemoveItem:
            return try stepListClearRemoveItem(op, instr, regs: &regs, allocated: &allocated)
        case .callCap:
            return try stepCallCap(instr, regs: &regs, signals: &signals,
                                   capRegistry: capRegistry, permissions: permissions)
        default:
            return nil
        }
    }

    /// The control families: branches and `MATCH_TAG`, register loads, the
    /// gas check, `EXTRACT_FIELD` and the free `HALT` (ADR-0021). Returns
    /// `nil` for opcodes outside the family.
    private static func stepControlOps(
        _ op: Opcode,
        _ instr: Instruction,
        regs: inout [FluxValue],
        nextIP: Int,
        offsets: [Int],
        gas: UInt32
    ) throws -> VMStep? {
        switch op {
        case .jump, .condJump, .condJumpNot, .matchTag:
            return try stepJumpOps(op, instr, regs: &regs, nextIP: nextIP, offsets: offsets)
        case .loadIntConst, .loadFloatConst, .loadBoolConst,
             .loadStrConst, .loadNull, .mov, .nop:
            return stepLoads(op, instr, regs: &regs)
        case .gasCheck:
            return try stepGasCheck(instr, gas: gas)
        case .extractField:
            return try stepExtractField(instr, regs: &regs)
        default:
            return nil
        }
    }
}
