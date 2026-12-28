package dev.flux.host.vm

/**
 * String opcode family (FLUX-088 split of the former `StepResult.kt` dispatch,
 * mirroring the Rust oracle's `vm/ops_string.rs`). Semantics: Appendix E §E.1 —
 * `STR_LEN` reports UTF-8 byte length; `STR_CONCAT` assigns a deterministic
 * synthetic id via the [StringResolver] (oracle `synthetic_str_id`); dynamic
 * canonical interning at runtime is out of MLP scope (ADR-flux-0028).
 */

/** `STR_INTERN` (carry the interned id) and `STR_EQ` (compare resolved text ids). */
internal fun stepStringEq(
    op: Opcode,
    instr: Instruction,
    regs: Array<FluxValue>,
    off: UInt,
): StepResult {
    when (op) {
        Opcode.STR_INTERN -> regs[instr.u8(0)] = FluxValue.StrVal(instr.u32(1).toUInt())
        Opcode.STR_EQ -> {
            val x = requireStr(regs[instr.u8(1)], off)
            val y = requireStr(regs[instr.u8(2)], off)
            regs[instr.u8(0)] = FluxValue.BoolVal(x == y)
        }
        else -> throw VmError(VmErrorKind.INVALID_DISPATCH, off)
    }
    return StepResult.Proceed
}

/**
 * `STR_LEN` resolves the interned id to text and reports its UTF-8 byte length
 * (Appendix E §E.1). The golden ISA vectors assume the oracle proxy "no live
 * table → length is the id's digit count", so the default
 * [DecimalStringResolver] reproduces that exactly; a real frame table (via
 * [TableStringResolver]) yields genuine length.
 */
internal fun stepStrLen(
    instr: Instruction,
    regs: Array<FluxValue>,
    off: UInt,
    strings: StringResolver,
): StepResult {
    val id = requireStr(regs[instr.u8(1)], off)
    val text = strings.resolve(id)
    regs[instr.u8(0)] = FluxValue.IntVal(text.toByteArray(Charsets.UTF_8).size.toLong())
    return StepResult.Proceed
}

/**
 * `STR_CONCAT` resolves both ids to text, joins them, and assigns a
 * deterministic synthetic id via the StringResolver (Appendix E §E.1; mirrors
 * the `flux-vm-ref` oracle's `synthetic_str_id`). A real frame table caches the
 * joined text so downstream ops observe the result, while the decimal fallback
 * resolver (no table) still produces a deterministic proxy id.
 */
internal fun stepStrConcat(
    instr: Instruction,
    regs: Array<FluxValue>,
    off: UInt,
    strings: StringResolver,
    allocated: AllocationCounter,
): StepResult {
    val x = requireStr(regs[instr.u8(1)], off)
    val y = requireStr(regs[instr.u8(2)], off)
    // The join materializes real text (the table resolver caches it) — charge
    // the resolved byte lengths, word-rounded like the oracle, BEFORE the
    // concat allocates (ADR-0060): an uncharged `x = x + x` loop doubles the
    // cached text per instruction.
    val xBytes = strings.resolve(x).toByteArray(Charsets.UTF_8).size
    val yBytes = strings.resolve(y).toByteArray(Charsets.UTF_8).size
    val wordRounded: (Int) -> Long = { bytes -> (bytes + 7L) / 8L * 8L }
    val xCharge = wordRounded(xBytes)
    val yCharge = wordRounded(yBytes)
    val joinCharge = wordRounded(xBytes + yBytes)
    if (allocated.add(xCharge) ||
        allocated.add(yCharge) ||
        allocated.add(joinCharge)
    ) {
        throw VmError(VmErrorKind.MEMORY_EXHAUSTED, off)
    }
    val resultId = strings.concat(x, y)
    regs[instr.u8(0)] = FluxValue.StrVal(resultId)
    return StepResult.Proceed
}

/** `TO_STRING` (0xD0, ADR-0043): render [regs[src]] to its textual form and intern it. */
internal fun stepToString(
    instr: Instruction,
    regs: Array<FluxValue>,
    strings: StringResolver,
    allocated: AllocationCounter,
): StepResult {
    val src = instr.u8(1)
    val rendered = renderToString(regs[src], strings)
    // The intern caches the rendered text — charge its word-rounded bytes
    // (ADR-0060), mirroring the oracle's `TO_STRING` charge.
    val bytes = rendered.toByteArray(Charsets.UTF_8).size.toLong()
    if (allocated.add((bytes + 7) / 8 * 8)) {
        throw VmError(VmErrorKind.MEMORY_EXHAUSTED, instr.offset)
    }
    regs[instr.u8(0)] = FluxValue.StrVal(strings.intern(rendered))
    return StepResult.Proceed
}
