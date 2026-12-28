package dev.flux.host.vm

/**
 * Executes a single [instr], mutating [regs]/[signals] in place — the FLUX-088
 * dispatcher over the per-opcode-family modules (the Kotlin mirror of the Rust
 * oracle's `vm/interp.rs` match). Any fault is thrown as a [VmError] and
 * converted at the run boundary; jumps are reported via [StepResult.JumpTo].
 *
 * Dispatch is a sealed `when (opcode)` over the [Opcode] enum — Kotlin lowers
 * this to a tableswitch, i.e. O(1) with no reflection and no per-call map
 * lookup (perf task 9, P2). The only per-call associative lookups are
 * [StringResolver.resolve] / [CapabilityRegistry.lookup], both O(1) hash maps,
 * so the hot per-event dispatch path is allocation-free apart from the
 * handler's own operands.
 */
internal fun executeInstruction(
    regs: Array<FluxValue>,
    instr: Instruction,
    signals: SignalStore,
    offsets: List<UInt>,
    nextIndex: Int,
    strings: StringResolver,
    capabilities: CapabilityRegistry,
    permissions: PermissionChecker,
    allocated: AllocationCounter,
): StepResult =
    stepDataOps(regs, instr, signals, offsets, nextIndex, strings, capabilities, permissions, allocated)
        ?: stepControlOps(instr, regs, offsets, nextIndex, strings)
        ?: throw VmError(VmErrorKind.INVALID_DISPATCH, instr.offset)

/**
 * The data-touching families: signals, arithmetic, comparison/boolean, string,
 * record/list memory, capability and await. Returns `null` for opcodes outside
 * the family so [executeInstruction] can fall through to [stepControlOps].
 */
private fun stepDataOps(
    regs: Array<FluxValue>,
    instr: Instruction,
    signals: SignalStore,
    offsets: List<UInt>,
    nextIndex: Int,
    strings: StringResolver,
    capabilities: CapabilityRegistry,
    permissions: PermissionChecker,
    allocated: AllocationCounter,
): StepResult? {
    val op = instr.opcode
    val off = instr.offset
    return when (op) {
        Opcode.READ_SIGNAL -> {
            regs[instr.u8(0)] = signals.read(instr.u32(1).toUInt()) ?: FluxValue.NullVal
            StepResult.Proceed
        }
        Opcode.WRITE_SIGNAL -> {
            signals.write(instr.u32(0).toUInt(), regs[instr.u8(4)])
            StepResult.Proceed
        }
        Opcode.EQ_I64, Opcode.LT_I64, Opcode.GT_I64, Opcode.LTE_I64, Opcode.GTE_I64 ->
            stepIntCompare(op, instr, regs, off)
        Opcode.ADD_I64, Opcode.SUB_I64, Opcode.MUL_I64, Opcode.DIV_I64, Opcode.MOD_I64 ->
            stepIntArith(op, instr, regs, off)
        Opcode.NEG_I64 -> stepNegInt(instr, regs, off)
        Opcode.EQ_F64, Opcode.LT_F64, Opcode.GT_F64 -> stepFloatCompare(op, instr, regs, off)
        Opcode.ADD_F64, Opcode.SUB_F64, Opcode.MUL_F64, Opcode.DIV_F64 ->
            stepFloatArith(op, instr, regs, off)
        Opcode.NEG_F64 -> stepNegFloat(instr, regs, off)
        Opcode.I64_TO_F64 -> stepIntToFloat(instr, regs, off)
        Opcode.F64_TO_I64 -> stepFloatToInt(instr, regs, off)
        Opcode.AND_BOOL, Opcode.OR_BOOL, Opcode.NOT_BOOL -> stepBoolLogic(op, instr, regs, off)
        Opcode.BOOL_EQ -> stepBoolEq(instr, regs, off)
        Opcode.IS_NULL -> stepIsNull(instr, regs)
        Opcode.RECORD_EQ -> stepRecordEq(instr, regs, off, allocated)
        Opcode.STR_INTERN, Opcode.STR_EQ -> stepStringEq(op, instr, regs, off)
        Opcode.STR_LEN -> stepStrLen(instr, regs, off, strings)
        Opcode.STR_CONCAT -> stepStrConcat(instr, regs, off, strings, allocated)
        Opcode.TO_STRING -> stepToString(instr, regs, strings, allocated)
        Opcode.ALLOC_RECORD, Opcode.GET_FIELD, Opcode.SET_FIELD ->
            stepRecordOps(op, instr, regs, off, allocated)
        Opcode.ALLOC_LIST, Opcode.LIST_PUSH, Opcode.LIST_GET, Opcode.LIST_LEN ->
            stepListOps(op, instr, regs, off, allocated)
        Opcode.LIST_CONCAT -> stepListConcat(instr, regs, off, allocated)
        Opcode.LIST_INSERT, Opcode.LIST_REMOVE -> stepListInsertRemove(op, instr, regs, off, allocated)
        Opcode.LIST_CLEAR, Opcode.LIST_REMOVE_ITEM -> stepListClearRemoveItem(op, instr, regs, off, allocated)
        Opcode.CALL_CAP -> stepCallCap(instr, regs, signals, capabilities, permissions, off)
        Opcode.AWAIT -> stepAwait(instr, regs, signals, nextIndex, off)
        else -> null
    }
}

/**
 * The control families: branches, register loads, gas check, `EXTRACT_FIELD`
 * and the free `HALT` (ADR-0021). Returns `null` for opcodes outside the
 * family; [executeInstruction] turns a double miss into the oracle's
 * `INVALID_DISPATCH` fault.
 */
private fun stepControlOps(
    instr: Instruction,
    regs: Array<FluxValue>,
    offsets: List<UInt>,
    nextIndex: Int,
    strings: StringResolver,
): StepResult? {
    val op = instr.opcode
    val off = instr.offset
    return when (op) {
        Opcode.JUMP, Opcode.COND_JUMP, Opcode.COND_JUMP_NOT, Opcode.MATCH_TAG ->
            stepJump(op, instr, regs, offsets, nextIndex, off)
        Opcode.LOAD_INT_CONST, Opcode.LOAD_FLOAT_CONST, Opcode.LOAD_BOOL_CONST,
        Opcode.LOAD_STR_CONST, Opcode.LOAD_NULL, Opcode.MOV, Opcode.NOP,
        ->
            stepLoads(op, instr, regs)
        Opcode.GAS_CHECK -> stepGasCheck(instr, regs, off)
        Opcode.HALT -> StepResult.Proceed
        Opcode.EXTRACT_FIELD -> {
            regs[instr.u8(0)] = getField(regs[instr.u8(3)], instr.u16(1).toUShort(), off)
            StepResult.Proceed
        }
        else -> null
    }
}
