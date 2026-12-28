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
            // The read materializes the field's copy — charge its deep size
            // (ADR-0060).
            val field = getField(regs[instr.u8(3)], instr.u16(1).toUShort(), off)
            if (allocated.add(MEMORY_WORD_BYTES * valueWords(field))) {
                throw VmError(VmErrorKind.MEMORY_EXHAUSTED, off)
            }
            regs[instr.u8(0)] = field
        }
        Opcode.SET_FIELD -> {
            // The stored value materializes a record slot — charge its deep
            // size before writing (ADR-0060).
            if (allocated.add(MEMORY_WORD_BYTES * valueWords(regs[instr.u8(3)]))) {
                throw VmError(VmErrorKind.MEMORY_EXHAUSTED, off)
            }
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
            // Charge the pushed value's deep word size, not a flat slot: the
            // `LIST_PUSH r0, r0` shape doubles the list per instruction and
            // must hit MEMORY_EXHAUSTED inside the gas budget (ADR-0060,
            // mirroring the oracle's `memory_pool.rs`).
            if (allocated.add(MEMORY_WORD_BYTES * valueWords(regs[instr.u8(1)]))) {
                throw VmError(VmErrorKind.MEMORY_EXHAUSTED, off)
            }
            val items = requireList(regs[instr.u8(0)], off).toMutableList()
            items.add(regs[instr.u8(1)])
            regs[instr.u8(0)] = FluxValue.ListVal(items)
        }
        Opcode.LIST_GET -> {
            val (items, i) = requireListIndex(regs[instr.u8(1)], instr.u8(2), off)
            if (allocated.add(MEMORY_WORD_BYTES * valueWords(items[i]))) {
                throw VmError(VmErrorKind.MEMORY_EXHAUSTED, off)
            }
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
    allocated: AllocationCounter,
): StepResult {
    val a = requireList(regs[instr.u8(1)], off)
    val b = requireList(regs[instr.u8(2)], off)
    // The concat materializes a fresh list of `words(a) + words(b)` slots
    // (ADR-0060); charge both operands before building it.
    if (allocated.add(MEMORY_WORD_BYTES * (valueWords(regs[instr.u8(1)]) + valueWords(regs[instr.u8(2)])))) {
        throw VmError(VmErrorKind.MEMORY_EXHAUSTED, off)
    }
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
    allocated: AllocationCounter,
): StepResult {
    val list = instr.u8(0)
    val idx = instr.u8(1)
    if (op == Opcode.LIST_INSERT &&
        allocated.add(MEMORY_WORD_BYTES * valueWords(regs[instr.u8(2)]))
    ) {
        throw VmError(VmErrorKind.MEMORY_EXHAUSTED, off)
    }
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
    allocated: AllocationCounter,
): StepResult {
    val list = instr.u8(0)
    if (op == Opcode.LIST_REMOVE_ITEM &&
        allocated.add(MEMORY_WORD_BYTES * valueWords(regs[instr.u8(1)]))
    ) {
        throw VmError(VmErrorKind.MEMORY_EXHAUSTED, off)
    }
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
