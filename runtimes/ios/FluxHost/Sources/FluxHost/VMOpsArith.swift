//  VMOpsArith.swift
//  Arithmetic opcode family of the native Flux VM (Appendix E §E.2): signed
//  and float ALU ops with oracle-parity wrapping and division semantics.
//
//  Split out of the former monolithic `FluxBytecodeVM.swift` (FLUX-088
//  slice 12). Each stepper is the verbatim arm body of the former three
//  evaluator switches (`run`, `execTailWith`, `runViaDispatchTable`), which
//  carried identical semantics for this family; faults are thrown as
//  `VmError` and each loop converts them at its own boundary (v1 `run`
//  propagates, the resumable tail catches into `.failure`).

import Foundation

extension FluxBytecodeVM {
    /// `ADD_I64` / `SUB_I64` / `MUL_I64` / `DIV_I64` / `MOD_I64` (ADR-0021
    /// wrapping; ADR-0023 integer division by zero raises `DivByZero`).
    static func stepIntArith(
        _ op: Opcode,
        _ instr: Instruction,
        regs: inout [FluxValue]
    ) throws -> VMStep {
        let reg = { (r: UInt8) -> FluxValue in regs[Int(r)] }
        let dst = instr.u8(0)
        let a = try requireInt(reg(instr.u8(1)), at: instr.offset)
        let b = try requireInt(reg(instr.u8(2)), at: instr.offset)
        let r: Int64
        switch op {
        case .addI64: r = a &+ b
        case .subI64: r = a &- b
        case .mulI64: r = a &* b
        case .divI64:
            if b == 0 { throw VmError.divByZero(offset: instr.offset) }
            r = wrappingDiv(a, b)
        case .modI64:
            if b == 0 { throw VmError.divByZero(offset: instr.offset) }
            r = wrappingRem(a, b)
        default:
            throw VmError.invalidDispatch(offset: instr.offset)
        }
        regs[Int(dst)] = .int(r)
        return .proceed
    }

    /// `NEG_I64` (two's-complement wrapping; T-604 NEG resolution).
    static func stepNegInt(
        _ instr: Instruction,
        regs: inout [FluxValue]
    ) throws -> VMStep {
        let reg = { (r: UInt8) -> FluxValue in regs[Int(r)] }
        let dst = instr.u8(0)
        let v = try requireInt(reg(instr.u8(1)), at: instr.offset)
        regs[Int(dst)] = .int(0 &- v)
        return .proceed
    }

    /// `ADD_F64` / `SUB_F64` / `MUL_F64` / `DIV_F64` (IEEE-754; ADR-0023
    /// float division by zero is `±inf`, never an error).
    static func stepFloatArith(
        _ op: Opcode,
        _ instr: Instruction,
        regs: inout [FluxValue]
    ) throws -> VMStep {
        let reg = { (r: UInt8) -> FluxValue in regs[Int(r)] }
        let dst = instr.u8(0)
        let a = try requireFloat(reg(instr.u8(1)), at: instr.offset)
        let b = try requireFloat(reg(instr.u8(2)), at: instr.offset)
        let r: Double
        switch op {
        case .addF64: r = a + b
        case .subF64: r = a - b
        case .mulF64: r = a * b
        case .divF64: r = fdiv(a, b)
        default:
            throw VmError.invalidDispatch(offset: instr.offset)
        }
        regs[Int(dst)] = .float(r)
        return .proceed
    }

    /// `NEG_F64`.
    static func stepNegFloat(
        _ instr: Instruction,
        regs: inout [FluxValue]
    ) throws -> VMStep {
        let reg = { (r: UInt8) -> FluxValue in regs[Int(r)] }
        let dst = instr.u8(0)
        let v = try requireFloat(reg(instr.u8(1)), at: instr.offset)
        regs[Int(dst)] = .float(-v)
        return .proceed
    }

    /// `I64_TO_F64`.
    static func stepIntToFloat(
        _ instr: Instruction,
        regs: inout [FluxValue]
    ) throws -> VMStep {
        let reg = { (r: UInt8) -> FluxValue in regs[Int(r)] }
        let dst = instr.u8(0)
        let v = try requireInt(reg(instr.u8(1)), at: instr.offset)
        regs[Int(dst)] = .float(Double(v))
        return .proceed
    }

    /// `F64_TO_I64` (saturating conversion, audit H1).
    static func stepFloatToInt(
        _ instr: Instruction,
        regs: inout [FluxValue]
    ) throws -> VMStep {
        let reg = { (r: UInt8) -> FluxValue in regs[Int(r)] }
        let dst = instr.u8(0)
        let v = try requireFloat(reg(instr.u8(1)), at: instr.offset)
        regs[Int(dst)] = .int(f64ToI64(v))
        return .proceed
    }
}
