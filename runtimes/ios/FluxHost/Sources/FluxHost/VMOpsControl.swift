//  VMOpsControl.swift
//  Control-flow opcode family of the native Flux VM (Appendix E §E.3):
//  signal-graph reads/writes, relative branches and `MATCH_TAG`, register
//  loads, the gas check (ADR-0021) and `EXTRACT_FIELD`.
//
//  Split out of the former monolithic `FluxBytecodeVM.swift` (FLUX-088
//  slice 12). Each stepper is the verbatim arm body of the former three
//  evaluator switches (`run`, `execTailWith`, `runViaDispatchTable`), which
//  carried identical semantics for this family; taken branches return
//  `.jump` so the calling loop rewrites `ip` exactly as the former
//  `continue` did.

import Foundation

extension FluxBytecodeVM {
    /// `READ_SIGNAL` / `WRITE_SIGNAL` against the generic signal store.
    static func stepSignalOps<S: SignalStore>(
        _ op: Opcode,
        _ instr: Instruction,
        regs: inout [FluxValue],
        signals: inout S
    ) -> VMStep {
        switch op {
        case .readSignal:
            let dst = instr.u8(0)
            let id = instr.u32(1)
            regs[Int(dst)] = signals.read(id) ?? .null
        case .writeSignal:
            let id = instr.u32(0)
            let src = instr.u8(4)
            signals.write(id, regs[Int(src)])
        default:
            break
        }
        return .proceed
    }

    /// `JUMP` / `COND_JUMP` / `COND_JUMP_NOT` / `MATCH_TAG`: resolve the
    /// relative target through `jumpTarget` and report it as `.jump`.
    static func stepJumpOps(
        _ op: Opcode,
        _ instr: Instruction,
        regs: inout [FluxValue],
        nextIP: Int,
        offsets: [Int]
    ) throws -> VMStep {
        switch op {
        case .jump:
            return .jump(try jumpTarget(instr, nextIP: nextIP, offsets: offsets, delta: instr.i32(0)))

        case .condJump, .condJumpNot:
            let taken = truthy(regs[Int(instr.u8(0))])
            let want = op == .condJump
            if taken == want {
                return .jump(try jumpTarget(instr, nextIP: nextIP, offsets: offsets, delta: instr.i32(1)))
            }
            return .proceed

        case .matchTag:
            let val = regs[Int(instr.u8(0))]
            let tag = instr.u32(1)
            var matched = false
            if case let .record(fields) = val, let first = fields.first {
                if case let .int(t) = first.value, t == Int64(tag) {
                    matched = true
                }
            }
            if matched {
                return .jump(try jumpTarget(instr, nextIP: nextIP, offsets: offsets, delta: instr.i32(5)))
            }
            return .proceed

        default:
            throw VmError.invalidDispatch(offset: instr.offset)
        }
    }

    /// `LOAD_INT_CONST` / `LOAD_FLOAT_CONST` / `LOAD_BOOL_CONST` /
    /// `LOAD_STR_CONST` / `LOAD_NULL` / `MOV` / `NOP`.
    static func stepLoads(
        _ op: Opcode,
        _ instr: Instruction,
        regs: inout [FluxValue]
    ) -> VMStep {
        switch op {
        case .loadIntConst:
            regs[Int(instr.u8(0))] = .int(instr.i64(1))
        case .loadFloatConst:
            regs[Int(instr.u8(0))] = .float(instr.f64(1))
        case .loadBoolConst:
            regs[Int(instr.u8(0))] = .bool(instr.u8(1) != 0)
        case .loadStrConst:
            regs[Int(instr.u8(0))] = .str(instr.u32(1))
        case .loadNull:
            regs[Int(instr.u8(0))] = .null
        case .mov:
            regs[Int(instr.u8(0))] = regs[Int(instr.u8(1))]
        case .nop:
            break
        default:
            break
        }
        return .proceed
    }

    /// `GAS_CHECK`: faults when the remaining gas is below the declared budget.
    static func stepGasCheck(
        _ instr: Instruction,
        gas: UInt32
    ) throws -> VMStep {
        let budget = instr.u32(0)
        if gas < budget {
            throw VmError.gasExhausted(offset: instr.offset)
        }
        return .proceed
    }

    /// `EXTRACT_FIELD` (same canonical-key lookup as `GET_FIELD`).
    static func stepExtractField(
        _ instr: Instruction,
        regs: inout [FluxValue]
    ) throws -> VMStep {
        let dst = instr.u8(0)
        let idx = Int(instr.u16(1))
        let field = try getField(regs[Int(instr.u8(3))], idx: idx, at: instr.offset)
        regs[Int(dst)] = field
        return .proceed
    }
}
