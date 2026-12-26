package dev.flux.host.vm

/**
 * Control-flow / load opcode family (FLUX-088 split of the former
 * `StepResult.kt` dispatch, mirroring the Rust oracle's `vm/ops_control.rs`).
 */

/** `JUMP`/`COND_JUMP`/`COND_JUMP_NOT`/`MATCH_TAG` — conditional and tagged branches. */
internal fun stepJump(
    op: Opcode,
    instr: Instruction,
    regs: Array<FluxValue>,
    offsets: List<UInt>,
    nextIndex: Int,
    off: UInt,
): StepResult {
    when (op) {
        Opcode.JUMP -> return StepResult.JumpTo(jumpTarget(instr, nextIndex, offsets, instr.i32(0)))
        Opcode.COND_JUMP, Opcode.COND_JUMP_NOT -> {
            val taken = truthy(regs[instr.u8(0)])
            if (taken == (op == Opcode.COND_JUMP)) {
                return StepResult.JumpTo(jumpTarget(instr, nextIndex, offsets, instr.i32(1)))
            }
            return StepResult.Proceed
        }
        Opcode.MATCH_TAG -> {
            val value = regs[instr.u8(0)]
            val tag = instr.u32(1).toUInt()
            val matched =
                value is FluxValue.RecordVal &&
                    value.fields.firstOrNull().let {
                        it != null && it.value is FluxValue.IntVal && it.value.value == tag.toLong()
                    }
            if (matched) {
                return StepResult.JumpTo(jumpTarget(instr, nextIndex, offsets, instr.i32(5)))
            }
            return StepResult.Proceed
        }
        else -> throw VmError(VmErrorKind.INVALID_DISPATCH, off)
    }
}

/**
 * `LOAD_INT_CONST`/`LOAD_FLOAT_CONST`/`LOAD_BOOL_CONST`/`LOAD_STR_CONST`/
 * `LOAD_NULL`/`MOV` — register-immediate loads (the `HALT` stop is handled in
 * the interpreter loop itself, ADR-0021).
 */
internal fun stepLoads(
    op: Opcode,
    instr: Instruction,
    regs: Array<FluxValue>,
): StepResult {
    when (op) {
        Opcode.LOAD_INT_CONST -> regs[instr.u8(0)] = FluxValue.IntVal(instr.i64(1))
        Opcode.LOAD_FLOAT_CONST -> regs[instr.u8(0)] = FluxValue.FloatVal(instr.f64(1))
        Opcode.LOAD_BOOL_CONST -> regs[instr.u8(0)] = FluxValue.BoolVal(instr.u8(1) != 0)
        Opcode.LOAD_STR_CONST -> regs[instr.u8(0)] = FluxValue.StrVal(instr.u32(1).toUInt())
        Opcode.LOAD_NULL -> regs[instr.u8(0)] = FluxValue.NullVal
        Opcode.MOV -> regs[instr.u8(0)] = regs[instr.u8(1)]
        Opcode.NOP -> StepResult.Proceed
        else -> throw VmError(VmErrorKind.INVALID_DISPATCH, instr.offset)
    }
    return StepResult.Proceed
}

/** `GAS_CHECK` (§E.3): fault `GAS_EXHAUSTED` when r15 dips below the budget. */
internal fun stepGasCheck(
    instr: Instruction,
    regs: Array<FluxValue>,
    off: UInt,
): StepResult {
    val budget = instr.u32(0).toUInt()
    if (regs[15] is FluxValue.IntVal) {
        val gas = (regs[15] as FluxValue.IntVal).value
        if (gas < budget.toLong()) {
            throw VmError(VmErrorKind.GAS_EXHAUSTED, off)
        }
    } else {
        throw VmError(VmErrorKind.GAS_EXHAUSTED, off)
    }
    return StepResult.Proceed
}
