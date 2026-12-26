package dev.flux.host.vm

/**
 * Record/list memory opcode family (FLUX-088 split of the former
 * `StepResult.kt` dispatch, mirroring the Rust oracle's `vm/ops_memory.rs`).
 * Allocation accounting: each field/list slot reserves 8 bytes (Appendix E
 * §E.1); past [FluxBytecodeVM.MEMORY_CAP_BYTES] the VM faults
 * `MEMORY_EXHAUSTED` rather than allocating (ADR-0015 / §NFR-SEC-003).
 */

/** `ALLOC_RECORD`/`GET_FIELD`/`SET_FIELD`. */
internal fun stepRecordOps(
    op: Opcode,
    instr: Instruction,
    regs: Array<FluxValue>,
    off: UInt,
    allocated: AllocationCounter,
): StepResult {
    when (op) {
        Opcode.ALLOC_RECORD -> {
            val count = instr.u16(1)
            if (allocated.add(count.toLong() * 8L)) {
                throw VmError(VmErrorKind.MEMORY_EXHAUSTED, off)
            }
            // Reserve capacity only; fields are upserted by canonical
            // `propIndex` via `SET_FIELD` (see `setField`). Records are keyed
            // by `propIndex`, not position, matching the wire layout.
            val fields = ArrayList<FluxValue.Field>(count)
            regs[instr.u8(0)] = FluxValue.RecordVal(fields)
        }
        Opcode.GET_FIELD -> {
            regs[instr.u8(0)] = getField(regs[instr.u8(3)], instr.u16(1).toUShort(), off)
        }
        Opcode.SET_FIELD -> {
            setField(regs, instr.u8(0), instr.u16(1).toUShort(), regs[instr.u8(3)], off)
        }
        else -> throw VmError(VmErrorKind.INVALID_DISPATCH, off)
    }
    return StepResult.Proceed
}

/** `ALLOC_LIST`/`LIST_PUSH`/`LIST_GET`/`LIST_LEN`. */
internal fun stepListOps(
    op: Opcode,
    instr: Instruction,
    regs: Array<FluxValue>,
    off: UInt,
    allocated: AllocationCounter,
): StepResult {
    when (op) {
        Opcode.ALLOC_LIST -> {
            val cap = instr.u16(1)
            if (allocated.add(cap.toLong() * 8L)) {
                throw VmError(VmErrorKind.MEMORY_EXHAUSTED, off)
            }
            regs[instr.u8(0)] = FluxValue.ListVal(ArrayList(cap))
        }
        Opcode.LIST_PUSH -> {
            if (allocated.add(8L)) {
                throw VmError(VmErrorKind.MEMORY_EXHAUSTED, off)
            }
            val items = requireList(regs[instr.u8(0)], off).toMutableList()
            items.add(regs[instr.u8(1)])
            regs[instr.u8(0)] = FluxValue.ListVal(items)
        }
        Opcode.LIST_GET -> {
            val (items, i) = requireListIndex(regs[instr.u8(1)], instr.u8(2), off)
            regs[instr.u8(0)] = items[i]
        }
        Opcode.LIST_LEN -> {
            regs[instr.u8(0)] = FluxValue.IntVal(requireList(regs[instr.u8(1)], off).size.toLong())
        }
        else -> throw VmError(VmErrorKind.INVALID_DISPATCH, off)
    }
    return StepResult.Proceed
}

/** `LIST_CONCAT`. */
internal fun stepListConcat(
    instr: Instruction,
    regs: Array<FluxValue>,
    off: UInt,
): StepResult {
    val a = requireList(regs[instr.u8(1)], off)
    val b = requireList(regs[instr.u8(2)], off)
    val items =
        ArrayList<FluxValue>(a.size + b.size).apply {
            addAll(a)
            addAll(b)
        }
    regs[instr.u8(0)] = FluxValue.ListVal(items)
    return StepResult.Proceed
}

/** `LIST_INSERT`/`LIST_REMOVE` — FLUX-072 dynamic-list mutation (mirror flux-vm-ref). */
internal fun stepListInsertRemove(
    op: Opcode,
    instr: Instruction,
    regs: Array<FluxValue>,
    off: UInt,
): StepResult {
    val list = instr.u8(0)
    val idx = instr.u8(1)
    val items = requireList(regs[list], off).toMutableList()
    when (op) {
        Opcode.LIST_INSERT -> {
            if (idx > items.size) {
                throw VmError(VmErrorKind.INDEX_OUT_OF_BOUNDS, off)
            }
            items.add(idx, regs[instr.u8(2)])
        }
        Opcode.LIST_REMOVE -> {
            if (idx >= items.size) {
                throw VmError(VmErrorKind.INDEX_OUT_OF_BOUNDS, off)
            }
            items.removeAt(idx)
        }
        else -> throw VmError(VmErrorKind.INVALID_DISPATCH, off)
    }
    regs[list] = FluxValue.ListVal(items)
    return StepResult.Proceed
}

/** `LIST_CLEAR`/`LIST_REMOVE_ITEM` — FLUX-072 dynamic-list mutation (mirror flux-vm-ref). */
internal fun stepListClearRemoveItem(
    op: Opcode,
    instr: Instruction,
    regs: Array<FluxValue>,
    off: UInt,
): StepResult {
    val list = instr.u8(0)
    val items = requireList(regs[list], off).toMutableList()
    when (op) {
        Opcode.LIST_CLEAR -> items.clear()
        Opcode.LIST_REMOVE_ITEM -> {
            val pos = items.indexOfFirst { it == regs[instr.u8(1)] }
            if (pos >= 0) items.removeAt(pos)
        }
        else -> throw VmError(VmErrorKind.INVALID_DISPATCH, off)
    }
    regs[list] = FluxValue.ListVal(items)
    return StepResult.Proceed
}
