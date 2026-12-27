//  VMOpsMemory.swift
//  Record and list opcode family of the native Flux VM (Appendix E §E.4):
//  record allocation/field access/equality and list construction, reads,
//  concatenation and the FLUX-072 dynamic mutations — all bounded by the
//  per-dispatch allocation budget (§NFR-SEC-003 / ADR-0015).
//
//  Split out of the former monolithic `FluxBytecodeVM.swift` (FLUX-088
//  slice 12). Each stepper is the verbatim arm body of the former three
//  evaluator switches (`run`, `execTailWith`, `runViaDispatchTable`), which
//  carried identical semantics for this family.

import Foundation

extension FluxBytecodeVM {
    /// `ALLOC_RECORD` / `GET_FIELD` / `SET_FIELD` / `RECORD_EQ`.
    static func stepRecordOps(
        _ op: Opcode,
        _ instr: Instruction,
        regs: inout [FluxValue],
        allocated: inout UInt64
    ) throws -> VMStep {
        let reg = { (r: UInt8) -> FluxValue in regs[Int(r)] }
        switch op {
        case .allocRecord:
            let dst = instr.u8(0)
            let count = Int(instr.u16(1))
            // Each field reserves two words of storage (a `UInt16` prop index
            // plus a `FluxValue` tagged union). Bounds the total against the
            // per-dispatch allocation budget (§NFR-SEC-003 / ADR-0015).
            allocated &+= UInt64(count) &* 16
            if allocated > allocationBudget {
                throw VmError.memoryExhausted(offset: instr.offset)
            }
            var fields: [(UInt16, FluxValue)] = []
            // Reserve capacity only; fields are upserted by canonical
            // `propIndex` via `SET_FIELD` (see `setField`). Records are
            // keyed by `propIndex`, not position, matching the wire layout.
            // (Audit H2: never pre-populate with positional nulls — allocation
            // starts empty on every evaluator path.)
            fields.reserveCapacity(count)
            regs[Int(dst)] = .record(fields)

        case .getField:
            let dst = instr.u8(0)
            let idx = Int(instr.u16(1))
            let field = try getField(reg(instr.u8(3)), idx: idx, at: instr.offset)
            regs[Int(dst)] = field

        case .setField:
            let obj = instr.u8(0)
            let idx = Int(instr.u16(1))
            let val = reg(instr.u8(3))
            try setField(&regs[Int(obj)], idx: idx, value: val, at: instr.offset)

        case .recordEq:
            let dst = instr.u8(0)
            let x = try requireRecord(reg(instr.u8(1)), at: instr.offset)
            let y = try requireRecord(reg(instr.u8(2)), at: instr.offset)
            regs[Int(dst)] = .bool(recordsEqual(x, y))

        default:
            throw VmError.invalidDispatch(offset: instr.offset)
        }
        return .proceed
    }

    /// `ALLOC_LIST` / `LIST_PUSH` / `LIST_GET` / `LIST_LEN` / `LIST_CONCAT`.
    static func stepListOps(
        _ op: Opcode,
        _ instr: Instruction,
        regs: inout [FluxValue],
        allocated: inout UInt64
    ) throws -> VMStep {
        let reg = { (r: UInt8) -> FluxValue in regs[Int(r)] }
        switch op {
        case .allocList:
            // A freshly allocated list reserves one word for its header.
            allocated &+= 8
            if allocated > allocationBudget {
                throw VmError.memoryExhausted(offset: instr.offset)
            }
            regs[Int(instr.u8(0))] = .list([])

        case .listPush:
            let list = instr.u8(0)
            let val = reg(instr.u8(1))
            // Pushing one element grows the backing storage by one word.
            allocated &+= 8
            if allocated > allocationBudget {
                throw VmError.memoryExhausted(offset: instr.offset)
            }
            guard case var .list(items) = regs[Int(list)] else {
                throw VmError.typeMismatch(offset: instr.offset)
            }
            items.append(val)
            regs[Int(list)] = .list(items)

        case .listGet:
            let dst = instr.u8(0)
            let items = try requireList(reg(instr.u8(1)), at: instr.offset)
            let i = Int(instr.u8(2))
            guard i < items.count else {
                throw VmError.indexOutOfBounds(offset: instr.offset)
            }
            regs[Int(dst)] = items[i]

        case .listLen:
            let items = try requireList(reg(instr.u8(1)), at: instr.offset)
            regs[Int(instr.u8(0))] = .int(Int64(items.count))

        case .listConcat:
            let dst = instr.u8(0)
            let a = try requireList(reg(instr.u8(1)), at: instr.offset)
            let b = try requireList(reg(instr.u8(2)), at: instr.offset)
            regs[Int(dst)] = .list(a + b)

        default:
            throw VmError.invalidDispatch(offset: instr.offset)
        }
        return .proceed
    }

    /// `LIST_INSERT` / `LIST_REMOVE` — the FLUX-072 dynamic mutations.
    /// `LIST_REMOVE` reads `list = u8(0), idx = u8(1)` (audit C11 / round-25:
    /// this copy once read `u8(1)/u8(2)`, one slot off, silently corrupting
    /// the list); the indices were ported from `flux-vm-ref`.
    static func stepListInsertRemove(
        _ op: Opcode,
        _ instr: Instruction,
        regs: inout [FluxValue]
    ) throws -> VMStep {
        let reg = { (r: UInt8) -> FluxValue in regs[Int(r)] }
        switch op {
        case .listInsert:
            let list = instr.u8(0)
            let idx = Int(instr.u8(1))
            let val = reg(instr.u8(2))
            guard case var .list(items) = regs[Int(list)] else {
                throw VmError.typeMismatch(offset: instr.offset)
            }
            if idx > items.count {
                throw VmError.indexOutOfBounds(offset: instr.offset)
            }
            items.insert(val, at: idx)
            regs[Int(list)] = .list(items)

        case .listRemove:
            let list = instr.u8(0)
            let idx = Int(instr.u8(1))
            guard case var .list(items) = regs[Int(list)] else {
                throw VmError.typeMismatch(offset: instr.offset)
            }
            if idx >= items.count {
                throw VmError.indexOutOfBounds(offset: instr.offset)
            }
            items.remove(at: idx)
            regs[Int(list)] = .list(items)

        default:
            throw VmError.invalidDispatch(offset: instr.offset)
        }
        return .proceed
    }

    /// `LIST_CLEAR` / `LIST_REMOVE_ITEM`.
    static func stepListClearRemoveItem(
        _ op: Opcode,
        _ instr: Instruction,
        regs: inout [FluxValue]
    ) throws -> VMStep {
        let reg = { (r: UInt8) -> FluxValue in regs[Int(r)] }
        switch op {
        case .listClear:
            let list = instr.u8(0)
            guard case var .list(items) = regs[Int(list)] else {
                throw VmError.typeMismatch(offset: instr.offset)
            }
            items.removeAll()
            regs[Int(list)] = .list(items)

        case .listRemoveItem:
            let list = instr.u8(0)
            let val = reg(instr.u8(1))
            guard case var .list(items) = regs[Int(list)] else {
                throw VmError.typeMismatch(offset: instr.offset)
            }
            if let pos = items.firstIndex(where: { $0 == val }) {
                items.remove(at: pos)
            }
            regs[Int(list)] = .list(items)

        default:
            throw VmError.invalidDispatch(offset: instr.offset)
        }
        return .proceed
    }
}
