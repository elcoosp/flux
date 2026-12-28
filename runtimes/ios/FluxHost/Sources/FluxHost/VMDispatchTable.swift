//  VMDispatchTable.swift
//  Experimental integer-tagged dispatch evaluator of the native Flux VM
//  (Perf #9). Behaviorally identical to `run`; dispatches through an
//  `Int`-tagged `switch` keyed by `opcodeIndex` rather than the enum
//  directly, so the cost of the two dispatch styles can be compared under
//  a micro-benchmark (`VMDispatchPerfTests`). Retained only if measurement
//  shows it is faster than the native enum `switch`; otherwise `run` stays
//  canonical. Audit T-316.2: `runViaDispatchTable` is test-only
//  (benchmark); internal visibility.
//
//  Split out of the former monolithic `FluxBytecodeVM.swift` (FLUX-088
//  slice 12). The opcode arms route through the same per-family steppers
//  as the canonical loops — except `CALL_CAP`, kept inline verbatim: the
//  experimental path predates the FLUX-049 permission gate and takes no
//  permission checker. Case tags use `opcodeIndex[.x, default: -1]`
//  instead of force-unwraps: `opcodeIndex` is built from `Opcode.allCases`
//  and is therefore total, so the `default` can never fire (and the
//  FLUX-087 gate bans force-unwraps in non-test source).

import Foundation

extension FluxBytecodeVM {
    /// The opcode → contiguous integer index used by `runViaDispatchTable`.
    /// Swift already lowers an `enum` `switch` to a jump table, so this index
    /// map is the explicit form of the same dispatch; it exists so the perf
    /// review's "LuaJIT-style closure table" hypothesis can be measured
    /// directly (see Perf #9). The canonical evaluator remains `run`.
    private static let opcodeIndex: [Opcode: Int] = Dictionary(
        uniqueKeysWithValues: Opcode.allCases.enumerated().map { ($0.element, $0.offset) }
    )

    internal static func runViaDispatchTable(
        _ bytecode: [UInt8],
        signals: inout SignalStore,
        payload: FluxValue,
        stringTable: any StringResolver = EmptyStringTable(),
        capRegistry: CapabilityRegistry = .dev
    ) throws -> VmOutcome {
        let program = try Instruction.decode(bytecode)
        let offsets = program.map { $0.offset }
        var regs = [FluxValue](repeating: .null, count: 16)
        regs[0] = payload
        var gas = entryGas
        regs[15] = .int(Int64(gas))
        var allocated: UInt64 = 0
        var stringTable = stringTable
        var ip = 0

        while ip < program.count {
            let instr = program[ip]
            let tag = opcodeIndex[instr.opcode, default: -1]
            if instr.opcode == .halt { break }
            if gas == 0 {
                throw VmError.gasExhausted(offset: instr.offset)
            }
            gas -= 1
            regs[15] = .int(Int64(gas))
            let nextIP = ip + 1
            let reg = { (r: UInt8) -> FluxValue in regs[Int(r)] }

            switch tag {
            case opcodeIndex[.nop, default: -1]:
                break
            case opcodeIndex[.readSignal, default: -1], opcodeIndex[.writeSignal, default: -1]:
                _ = stepSignalOps(instr.opcode, instr, regs: &regs, signals: &signals)
            case opcodeIndex[.addI64, default: -1], opcodeIndex[.subI64, default: -1],
                 opcodeIndex[.mulI64, default: -1], opcodeIndex[.divI64, default: -1],
                 opcodeIndex[.modI64, default: -1]:
                _ = try stepIntArith(instr.opcode, instr, regs: &regs)
            case opcodeIndex[.negI64, default: -1]:
                _ = try stepNegInt(instr, regs: &regs)
            case opcodeIndex[.eqI64, default: -1], opcodeIndex[.ltI64, default: -1],
                 opcodeIndex[.gtI64, default: -1], opcodeIndex[.lteI64, default: -1],
                 opcodeIndex[.gteI64, default: -1]:
                _ = try stepIntCompare(instr.opcode, instr, regs: &regs)
            case opcodeIndex[.addF64, default: -1], opcodeIndex[.subF64, default: -1],
                 opcodeIndex[.mulF64, default: -1], opcodeIndex[.divF64, default: -1]:
                _ = try stepFloatArith(instr.opcode, instr, regs: &regs)
            case opcodeIndex[.negF64, default: -1]:
                _ = try stepNegFloat(instr, regs: &regs)
            case opcodeIndex[.eqF64, default: -1], opcodeIndex[.ltF64, default: -1],
                 opcodeIndex[.gtF64, default: -1]:
                _ = try stepFloatCompare(instr.opcode, instr, regs: &regs)
            case opcodeIndex[.i64ToF64, default: -1]:
                _ = try stepIntToFloat(instr, regs: &regs)
            case opcodeIndex[.f64ToI64, default: -1]:
                _ = try stepFloatToInt(instr, regs: &regs)
            case opcodeIndex[.andBool, default: -1], opcodeIndex[.orBool, default: -1]:
                _ = try stepBoolLogic(instr.opcode, instr, regs: &regs)
            case opcodeIndex[.notBool, default: -1]:
                _ = try stepNotBool(instr, regs: &regs)
            case opcodeIndex[.boolEq, default: -1]:
                _ = try stepBoolEq(instr, regs: &regs)
            case opcodeIndex[.strIntern, default: -1], opcodeIndex[.strEq, default: -1],
                 opcodeIndex[.strLen, default: -1], opcodeIndex[.strConcat, default: -1],
                 opcodeIndex[.toString, default: -1]:
                _ = try stepStringOps(instr.opcode, instr, regs: &regs, stringTable: &stringTable, allocated: &allocated)
            case opcodeIndex[.jump, default: -1], opcodeIndex[.condJump, default: -1],
                 opcodeIndex[.condJumpNot, default: -1], opcodeIndex[.matchTag, default: -1]:
                let step = try stepJumpOps(instr.opcode, instr, regs: &regs, nextIP: nextIP, offsets: offsets)
                if case let .jump(target) = step {
                    ip = target
                    continue
                }
            case opcodeIndex[.allocRecord, default: -1], opcodeIndex[.getField, default: -1],
                 opcodeIndex[.setField, default: -1], opcodeIndex[.recordEq, default: -1]:
                _ = try stepRecordOps(instr.opcode, instr, regs: &regs, allocated: &allocated)
            case opcodeIndex[.allocList, default: -1], opcodeIndex[.listPush, default: -1],
                 opcodeIndex[.listGet, default: -1], opcodeIndex[.listLen, default: -1],
                 opcodeIndex[.listConcat, default: -1]:
                _ = try stepListOps(instr.opcode, instr, regs: &regs, allocated: &allocated)
            case opcodeIndex[.callCap, default: -1]:
                let resultReg = instr.u8(0)
                let capID = instr.u32(1)
                let methodID = instr.u16(5)
                let argsReg = instr.u8(7)
                guard let impl = capRegistry.lookup(capID, methodID) else {
                    throw VmError.typeMismatch(offset: instr.offset)
                }
                do {
                    let result = try impl(capID, methodID, reg(argsReg), &signals)
                    regs[Int(resultReg)] = .int(Int64(result))
                } catch let err as VmError { throw err } catch { throw VmError.typeMismatch(offset: instr.offset) }
            case opcodeIndex[.extractField, default: -1]:
                _ = try stepExtractField(instr, regs: &regs)
            case opcodeIndex[.loadIntConst, default: -1], opcodeIndex[.loadFloatConst, default: -1],
                 opcodeIndex[.loadBoolConst, default: -1], opcodeIndex[.loadStrConst, default: -1],
                 opcodeIndex[.loadNull, default: -1], opcodeIndex[.mov, default: -1]:
                _ = stepLoads(instr.opcode, instr, regs: &regs)
            case opcodeIndex[.gasCheck, default: -1]:
                _ = try stepGasCheck(instr, gas: gas)
            // Round-25: these five opcodes were missing from the dispatch-table
            // variant, and its `default` panics — so running any program with
            // them through `runViaDispatchTable` crashed the process. They are
            // now byte-for-byte equivalent to their switch-path arms.
            case opcodeIndex[.isNull, default: -1]:
                _ = stepIsNull(instr, regs: &regs)
            case opcodeIndex[.listInsert, default: -1], opcodeIndex[.listRemove, default: -1]:
                _ = try stepListInsertRemove(instr.opcode, instr, regs: &regs, allocated: &allocated)
            case opcodeIndex[.listClear, default: -1], opcodeIndex[.listRemoveItem, default: -1]:
                _ = try stepListClearRemoveItem(instr.opcode, instr, regs: &regs, allocated: &allocated)
            default:
                fatalError("unknown opcode tag \(tag)")
            }

            ip = nextIP
            // Audit H11: per-instruction telemetry only in DEBUG.
            #if DEBUG
            fluxDevtoolsEmit(.vmStep(bytecodeOffset: UInt32(instr.offset), opcode: instr.opcode.rawValue, registers: regs, gasRemaining: gas))
            #endif
        }

        return VmOutcome(signals: signals.snapshot(), registers: regs, gasUsed: entryGas - gas)
    }
}
