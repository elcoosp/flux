//  VMOpsString.swift
//  String opcode family of the native Flux VM (Appendix E §E.1): intern,
//  equality, length (byte count, T-335.1), concatenation (T-604.9 synthetic
//  ids via the live table) and `TO_STRING` (ADR-0043).
//
//  Split out of the former monolithic `FluxBytecodeVM.swift` (FLUX-088
//  slice 12). Each stepper is the verbatim arm body of the former three
//  evaluator switches (`run`, `execTailWith`, `runViaDispatchTable`), which
//  carried identical semantics for this family.

import Foundation

extension FluxBytecodeVM {
    /// `STR_INTERN` / `STR_EQ` / `STR_LEN` / `STR_CONCAT` / `TO_STRING`.
    /// `stringTable` is inout: `STR_CONCAT` and `TO_STRING` intern derived
    /// text into the live table so later reads resolve them.
    static func stepStringOps(
        _ op: Opcode,
        _ instr: Instruction,
        regs: inout [FluxValue],
        stringTable: inout any StringResolver,
        allocated: inout UInt64
    ) throws -> VMStep {
        let reg = { (r: UInt8) -> FluxValue in regs[Int(r)] }
        switch op {
        case .strIntern:
            regs[Int(instr.u8(0))] = .str(instr.u32(1))

        case .strEq:
            let dst = instr.u8(0)
            let x = try requireStr(reg(instr.u8(1)), at: instr.offset)
            let y = try requireStr(reg(instr.u8(2)), at: instr.offset)
            regs[Int(dst)] = .bool(x == y)

        case .strLen:
            let dst = instr.u8(0)
            let id = try requireStr(reg(instr.u8(1)), at: instr.offset)
            // Byte length of the resolved string (Appendix E §E.1). When the
            // string table is absent (no frame in scope), fall back to the
            // decimal digit count of the id so the value stays deterministic
            // and the golden conformance vectors still hold.
            let len: Int
            if let resolved = stringTable.lookup(id) {
                len = resolved.utf8.count
            } else {
                len = digitCount(id)
            }
            regs[Int(dst)] = .int(Int64(len))

        case .strConcat:
            let dst = instr.u8(0)
            let x = try requireStr(reg(instr.u8(1)), at: instr.offset)
            let y = try requireStr(reg(instr.u8(2)), at: instr.offset)
            guard let a = stringTable.lookup(x), let b = stringTable.lookup(y) else {
                // Without a live string table we cannot concatenate concrete
                // text; the closure is being evaluated outside a frame (e.g.
                // a conformance vector), where this opcode is not exercised.
                throw VmError.memoryExhausted(offset: instr.offset)
            }
            // The join materializes real text the table caches — charge the
            // resolved byte lengths, word-rounded like the oracle, BEFORE the
            // concat allocates (ADR-0060): an uncharged `x = x + x` loop
            // doubles the cached text per instruction.
            let chargeBytes: (Int) -> UInt64 = { bytes in
                (UInt64(bytes) + VMAllocationPool.wordBytes - 1) / VMAllocationPool.wordBytes
                    * VMAllocationPool.wordBytes
            }
            allocated &+= chargeBytes(a.utf8.count)
            allocated &+= chargeBytes(b.utf8.count)
            allocated &+= chargeBytes(a.utf8.count + b.utf8.count)
            if allocated > allocationBudget {
                throw VmError.memoryExhausted(offset: instr.offset)
            }
            let combined = a + b
            let newId = stringTable.intern(combined)
            regs[Int(dst)] = .str(newId)

        case .toString:
            let dst = instr.u8(0)
            let src = reg(instr.u8(1))
            let rendered = renderForToString(src, table: stringTable)
            // The intern caches the rendered text — charge its word-rounded
            // bytes (ADR-0060), mirroring the oracle's `TO_STRING` charge.
            let bytes = UInt64(rendered.utf8.count)
            allocated &+= (bytes + VMAllocationPool.wordBytes - 1)
                / VMAllocationPool.wordBytes * VMAllocationPool.wordBytes
            if allocated > allocationBudget {
                throw VmError.memoryExhausted(offset: instr.offset)
            }
            regs[Int(dst)] = .str(stringTable.intern(rendered))

        default:
            throw VmError.invalidDispatch(offset: instr.offset)
        }
        return .proceed
    }
}
