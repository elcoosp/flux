//  VMOpsCompare.swift
//  Comparison and boolean opcode family of the native Flux VM (Appendix E
//  §E.2): integer/float compares, boolean logic and record equality.
//
//  Split out of the former monolithic `FluxBytecodeVM.swift` (FLUX-088
//  slice 12). Each stepper is the verbatim arm body of the former three
//  evaluator switches (`run`, `execTailWith`, `runViaDispatchTable`), which
//  carried identical semantics for this family.

import Foundation

extension FluxBytecodeVM {
    /// `EQ_I64` / `LT_I64` / `GT_I64` / `LTE_I64` / `GTE_I64`.
    static func stepIntCompare(
        _ op: Opcode,
        _ instr: Instruction,
        regs: inout [FluxValue]
    ) throws -> VMStep {
        let reg = { (r: UInt8) -> FluxValue in regs[Int(r)] }
        let dst = instr.u8(0)
        let a = try requireInt(reg(instr.u8(1)), at: instr.offset)
        let b = try requireInt(reg(instr.u8(2)), at: instr.offset)
        let r: Bool
        switch op {
        case .eqI64: r = a == b
        case .ltI64: r = a < b
        case .gtI64: r = a > b
        case .lteI64: r = a <= b
        case .gteI64: r = a >= b
        default:
            throw VmError.invalidDispatch(offset: instr.offset)
        }
        regs[Int(dst)] = .bool(r)
        return .proceed
    }

    /// `EQ_F64` / `LT_F64` / `GT_F64`.
    static func stepFloatCompare(
        _ op: Opcode,
        _ instr: Instruction,
        regs: inout [FluxValue]
    ) throws -> VMStep {
        let reg = { (r: UInt8) -> FluxValue in regs[Int(r)] }
        let dst = instr.u8(0)
        let a = try requireFloat(reg(instr.u8(1)), at: instr.offset)
        let b = try requireFloat(reg(instr.u8(2)), at: instr.offset)
        let r: Bool
        switch op {
        case .eqF64: r = (a == b)
        case .ltF64: r = a < b
        case .gtF64: r = a > b
        default:
            throw VmError.invalidDispatch(offset: instr.offset)
        }
        regs[Int(dst)] = .bool(r)
        return .proceed
    }

    /// `AND_BOOL` / `OR_BOOL`.
    static func stepBoolLogic(
        _ op: Opcode,
        _ instr: Instruction,
        regs: inout [FluxValue]
    ) throws -> VMStep {
        let reg = { (r: UInt8) -> FluxValue in regs[Int(r)] }
        let dst = instr.u8(0)
        let x = try requireBool(reg(instr.u8(1)), at: instr.offset)
        let y = try requireBool(reg(instr.u8(2)), at: instr.offset)
        switch op {
        case .andBool: regs[Int(dst)] = .bool(x && y)
        case .orBool: regs[Int(dst)] = .bool(x || y)
        default:
            throw VmError.invalidDispatch(offset: instr.offset)
        }
        return .proceed
    }

    /// `NOT_BOOL`.
    static func stepNotBool(
        _ instr: Instruction,
        regs: inout [FluxValue]
    ) throws -> VMStep {
        let reg = { (r: UInt8) -> FluxValue in regs[Int(r)] }
        let dst = instr.u8(0)
        let v = try requireBool(reg(instr.u8(1)), at: instr.offset)
        regs[Int(dst)] = .bool(!v)
        return .proceed
    }

    /// `BOOL_EQ` (T-215: present in `Opcode::ALL` on the oracle).
    static func stepBoolEq(
        _ instr: Instruction,
        regs: inout [FluxValue]
    ) throws -> VMStep {
        let reg = { (r: UInt8) -> FluxValue in regs[Int(r)] }
        let dst = instr.u8(0)
        let x = try requireBool(reg(instr.u8(1)), at: instr.offset)
        let y = try requireBool(reg(instr.u8(2)), at: instr.offset)
        regs[Int(dst)] = .bool(x == y)
        return .proceed
    }

    /// `IS_NULL` (FLUX-053 null-safe access, mirror flux-vm-ref IsNull):
    /// `dst` is `true` iff `src` holds `.null`. Operand order matches the
    /// oracle (dst = u8(0), src = u8(1)); see tests/isa-vectors/is_null_*.json.
    static func stepIsNull(
        _ instr: Instruction,
        regs: inout [FluxValue]
    ) -> VMStep {
        let src = Int(instr.u8(1))
        regs[Int(instr.u8(0))] = .bool(regs[src] == .null)
        return .proceed
    }

    /// `RECORD_EQ` (structural equality over canonical prop indices).
    static func stepRecordEq(
        _ instr: Instruction,
        regs: inout [FluxValue],
        allocated: inout UInt64
    ) throws -> VMStep {
        let reg = { (r: UInt8) -> FluxValue in regs[Int(r)] }
        let dst = instr.u8(0)
        // Structural equality traverses both records' deep sizes (ADR-0060).
        allocated &+= (VMAllocationPool.valueWords(reg(instr.u8(1)))
            + VMAllocationPool.valueWords(reg(instr.u8(2)))) &* VMAllocationPool.wordBytes
        if allocated > allocationBudget {
            throw VmError.memoryExhausted(offset: instr.offset)
        }
        let x = try requireRecord(reg(instr.u8(1)), at: instr.offset)
        let y = try requireRecord(reg(instr.u8(2)), at: instr.offset)
        regs[Int(dst)] = .bool(recordsEqual(x, y))
        return .proceed
    }
}
