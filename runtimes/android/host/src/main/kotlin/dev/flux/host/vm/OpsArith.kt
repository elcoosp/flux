package dev.flux.host.vm

/**
 * Arithmetic opcode family (FLUX-088 split of the former `StepResult.kt`
 * dispatch, mirroring the Rust oracle's `vm/ops_arith.rs`). Semantics: ADR-0023
 * (integer `DIV`/`MOD` by zero raises `DivByZero`; float `DIV` by zero is IEEE
 * `±inf` via [fdiv]) and the T-604.14 `-0.0` handling in [fdiv].
 */

/** `ADD_I64`/`SUB_I64`/`MUL_I64`/`DIV_I64`/`MOD_I64`. */
internal fun stepIntArith(
    op: Opcode,
    instr: Instruction,
    regs: Array<FluxValue>,
    off: UInt,
): StepResult {
    val dst = instr.u8(0)
    val (x, y) = requireInts(regs[instr.u8(1)], regs[instr.u8(2)], off)
    val r =
        when (op) {
            Opcode.ADD_I64 -> x + y
            Opcode.SUB_I64 -> x - y
            Opcode.MUL_I64 -> x * y
            Opcode.DIV_I64 -> {
                if (y == 0L) throw VmError(VmErrorKind.DIV_BY_ZERO, off)
                x / y
            }
            Opcode.MOD_I64 -> {
                if (y == 0L) throw VmError(VmErrorKind.DIV_BY_ZERO, off)
                x % y
            }
            else -> throw VmError(VmErrorKind.INVALID_DISPATCH, off)
        }
    regs[dst] = FluxValue.IntVal(r)
    return StepResult.Proceed
}

/** `NEG_I64` (T-604.x: wrapping negation, mirroring the oracle). */
internal fun stepNegInt(
    instr: Instruction,
    regs: Array<FluxValue>,
    off: UInt,
): StepResult {
    regs[instr.u8(0)] = FluxValue.IntVal(-requireInt(regs[instr.u8(1)], off))
    return StepResult.Proceed
}

/** `ADD_F64`/`SUB_F64`/`MUL_F64`/`DIV_F64`. */
internal fun stepFloatArith(
    op: Opcode,
    instr: Instruction,
    regs: Array<FluxValue>,
    off: UInt,
): StepResult {
    val dst = instr.u8(0)
    val (x, y) = requireFloats(regs[instr.u8(1)], regs[instr.u8(2)], off)
    val r =
        when (op) {
            Opcode.ADD_F64 -> x + y
            Opcode.SUB_F64 -> x - y
            Opcode.MUL_F64 -> x * y
            Opcode.DIV_F64 -> fdiv(x, y)
            else -> throw VmError(VmErrorKind.INVALID_DISPATCH, off)
        }
    regs[dst] = FluxValue.FloatVal(r)
    return StepResult.Proceed
}

/** `NEG_F64`. */
internal fun stepNegFloat(
    instr: Instruction,
    regs: Array<FluxValue>,
    off: UInt,
): StepResult {
    regs[instr.u8(0)] = FluxValue.FloatVal(-requireFloat(regs[instr.u8(1)], off))
    return StepResult.Proceed
}

/** `I64_TO_F64`. */
internal fun stepIntToFloat(
    instr: Instruction,
    regs: Array<FluxValue>,
    off: UInt,
): StepResult {
    regs[instr.u8(0)] = FluxValue.FloatVal(requireInt(regs[instr.u8(1)], off).toDouble())
    return StepResult.Proceed
}

/** `F64_TO_I64`. */
internal fun stepFloatToInt(
    instr: Instruction,
    regs: Array<FluxValue>,
    off: UInt,
): StepResult {
    regs[instr.u8(0)] = FluxValue.IntVal(requireFloat(regs[instr.u8(1)], off).toLong())
    return StepResult.Proceed
}
