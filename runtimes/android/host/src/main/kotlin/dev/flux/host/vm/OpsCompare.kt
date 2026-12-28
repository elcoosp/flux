package dev.flux.host.vm

/**
 * Comparison / boolean-logic opcode family (FLUX-088 split of the former
 * `StepResult.kt` dispatch, mirroring the Rust oracle's `vm/ops_compare.rs`).
 */

/** `EQ_I64`/`LT_I64`/`GT_I64`/`LTE_I64`/`GTE_I64`. */
internal fun stepIntCompare(
    op: Opcode,
    instr: Instruction,
    regs: Array<FluxValue>,
    off: UInt,
): StepResult {
    val dst = instr.u8(0)
    val (x, y) = requireInts(regs[instr.u8(1)], regs[instr.u8(2)], off)
    val r =
        when (op) {
            Opcode.EQ_I64 -> x == y
            Opcode.LT_I64 -> x < y
            Opcode.GT_I64 -> x > y
            Opcode.LTE_I64 -> x <= y
            Opcode.GTE_I64 -> x >= y
            else -> throw VmError(VmErrorKind.INVALID_DISPATCH, off)
        }
    regs[dst] = FluxValue.BoolVal(r)
    return StepResult.Proceed
}

/** `EQ_F64`/`LT_F64`/`GT_F64` (oracle parity: no LTE/GTE for floats). */
internal fun stepFloatCompare(
    op: Opcode,
    instr: Instruction,
    regs: Array<FluxValue>,
    off: UInt,
): StepResult {
    val dst = instr.u8(0)
    val (x, y) = requireFloats(regs[instr.u8(1)], regs[instr.u8(2)], off)
    val r =
        when (op) {
            Opcode.EQ_F64 -> x == y
            Opcode.LT_F64 -> x < y
            Opcode.GT_F64 -> x > y
            else -> throw VmError(VmErrorKind.INVALID_DISPATCH, off)
        }
    regs[dst] = FluxValue.BoolVal(r)
    return StepResult.Proceed
}

/** `AND_BOOL`/`OR_BOOL`/`NOT_BOOL`. */
internal fun stepBoolLogic(
    op: Opcode,
    instr: Instruction,
    regs: Array<FluxValue>,
    off: UInt,
): StepResult {
    val r =
        when (op) {
            Opcode.AND_BOOL -> {
                val (x, y) = requireBools(regs[instr.u8(1)], regs[instr.u8(2)], off)
                x && y
            }
            Opcode.OR_BOOL -> {
                val (x, y) = requireBools(regs[instr.u8(1)], regs[instr.u8(2)], off)
                x || y
            }
            Opcode.NOT_BOOL -> !requireBool(regs[instr.u8(1)], off)
            else -> throw VmError(VmErrorKind.INVALID_DISPATCH, off)
        }
    regs[instr.u8(0)] = FluxValue.BoolVal(r)
    return StepResult.Proceed
}

/** `BOOL_EQ`. */
internal fun stepBoolEq(
    instr: Instruction,
    regs: Array<FluxValue>,
    off: UInt,
): StepResult {
    val x = requireBool(regs[instr.u8(1)], off)
    val y = requireBool(regs[instr.u8(2)], off)
    regs[instr.u8(0)] = FluxValue.BoolVal(x == y)
    return StepResult.Proceed
}

/**
 * `IS_NULL` — FLUX-053 null-safe access (mirror flux-vm-ref IsNull): `dst` is
 * `true` iff `src` holds `Null`. Operand order matches the oracle
 * (dst = u8(0), src = u8(1)); see tests/isa-vectors/is_null_*.json.
 */
internal fun stepIsNull(
    instr: Instruction,
    regs: Array<FluxValue>,
): StepResult {
    val src = instr.u8(1)
    regs[instr.u8(0)] = FluxValue.BoolVal(regs[src] == FluxValue.NullVal)
    return StepResult.Proceed
}

/** `RECORD_EQ` — structural equality of two record values. */
internal fun stepRecordEq(
    instr: Instruction,
    regs: Array<FluxValue>,
    off: UInt,
    allocated: AllocationCounter,
): StepResult {
    // Structural equality traverses both records' deep sizes (ADR-0060).
    if (allocated.add(
            MEMORY_WORD_BYTES *
                (valueWords(regs[instr.u8(1)]) + valueWords(regs[instr.u8(2)])),
        )
    ) {
        throw VmError(VmErrorKind.MEMORY_EXHAUSTED, off)
    }
    val x = requireRecord(regs[instr.u8(1)], off)
    val y = requireRecord(regs[instr.u8(2)], off)
    regs[instr.u8(0)] = FluxValue.BoolVal(x == y)
    return StepResult.Proceed
}
