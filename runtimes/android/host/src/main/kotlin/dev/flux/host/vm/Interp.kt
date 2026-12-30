package dev.flux.host.vm

import dev.flux.host.vm.FluxBytecodeVM.RunResult
import dev.flux.host.vm.FluxBytecodeVM.SuspendState
import dev.flux.host.vm.debug.DebugControl
import dev.flux.host.vm.debug.TelemetryBridge
import dev.flux.host.vm.debug.TelemetryEvent

/**
 * The shared fetch-decode-execute interpreter tail (FLUX-088 split of the
 * former `FluxBytecodeVM.kt`, mirroring the Rust oracle's `vm/interp.rs`): the
 * loop [FluxBytecodeVM.run], [FluxBytecodeVM.runResumable] and
 * [FluxBytecodeVM.resume] all funnel into, plus the per-dispatch allocation
 * counter it threads through every instruction.
 */

/**
 * The [SuspendState.futureReg] value of a DevTools debug suspension (FLUX-062):
 * no register holds a future there, and the executor's AWAIT settle path never
 * reads it because it parks `debug` states instead.
 */
internal const val AWAIT_NO_FUTURE_REG: Int = -1

/**
 * Runs [program] from [startIndex] until `HALT` or `AWAIT`. The `AWAIT` opcode
 * returns a [RunResult.Suspended] carrying the next program index. Mirrors
 * [executeInstruction] exactly; the only suspension-specific branch is the
 * `AWAIT` step result. Gas semantics: every non-`HALT` instruction costs one
 * unit (ADR-0021, "HALT is free") and r15 mirrors the remaining budget
 * (Appendix E §E.3) — exhaustion faults `GAS_EXHAUSTED` like the oracle's
 * `Err(VmError::GasExhausted)`.
 */
internal fun execTail(
    program: List<Instruction>,
    offsets: List<UInt>,
    signals: SignalStore,
    startIndex: Int,
    initialRegs: Array<FluxValue>,
    initialGas: UInt,
    strings: StringResolver,
    capabilities: CapabilityRegistry,
    permissions: PermissionChecker,
): RunResult {
    val regs = initialRegs.copyOf()
    var gas: UInt = initialGas
    val allocated = AllocationCounter(0L)
    var ipIndex = startIndex

    while (ipIndex < program.size) {
        val instr = program[ipIndex]
        if (instr.opcode == Opcode.HALT) break
        // DevTools gate (FLUX-062): a paused/breakpoint run suspends BEFORE
        // executing, so the debugger observes the exact instruction boundary
        // it stopped at (zero cost when no debugger attached: one boolean read).
        if (DebugControl.suspendBefore(instr.offset)) {
            return RunResult.Suspended(
                suspendAt(program, ipIndex, regs, gas, signals, AWAIT_NO_FUTURE_REG, debug = true),
            )
        }
        if (gas == 0u) return RunResult.Fault(VmErrorKind.GAS_EXHAUSTED, instr.offset)
        gas -= 1u
        regs[15] = FluxValue.IntVal(gas.toLong())

        val result =
            try {
                executeInstruction(
                    regs, instr, signals, offsets, ipIndex + 1,
                    strings, capabilities, permissions, allocated,
                )
            } catch (e: VmError) {
                // Faults are terminal failures, mirroring the Rust `flux-vm-ref`
                // oracle which returns `Err(VmError)`. Swallowing the fault as a
                // `Halt` (success) would disagree with the golden ISA vectors and
                // hide genuine opcode errors from the host.
                return RunResult.Fault(e.kind, e.offset)
            }

        ipIndex =
            when (result) {
                is StepResult.JumpTo -> result.index
                StepResult.Proceed -> ipIndex + 1
                is StepResult.Suspend -> return suspendAt(program, result, regs, gas, signals)
            }
        emitStepTelemetry(instr, regs, gas)
        // DevTools gate (FLUX-062): a `Step` runs exactly this one instruction,
        // then pauses at the next boundary.
        if (DebugControl.suspendAfterStep()) {
            return RunResult.Suspended(
                suspendAt(program, ipIndex, regs, gas, signals, AWAIT_NO_FUTURE_REG, debug = true),
            )
        }
    }

    return RunResult.Halt(VmOutcome(signals.snapshot(), regs, FluxBytecodeVM.ENTRY_GAS - gas))
}

/** Assembles the [RunResult.Suspended] continuation captured at an `AWAIT` (ADR-0044). */
private fun suspendAt(
    program: List<Instruction>,
    suspend: StepResult.Suspend,
    regs: Array<FluxValue>,
    gas: UInt,
    signals: SignalStore,
): RunResult.Suspended =
    RunResult.Suspended(
        suspendAt(program, suspend.resumeIndex, regs, gas, signals, suspend.futureReg, debug = false),
    )

/**
 * Assembles a [SuspendState] at [resumeIndex]. A `debug` suspend is a DevTools
 * pause/step/breakpoint boundary (FLUX-062), not an `AWAIT`: the executor parks
 * it instead of resolving a future ([futureReg] is [AWAIT_NO_FUTURE_REG] there),
 * and resuming it re-enters with the captured register file untouched (the
 * caller passes `state.registers[0]` back as the resume value so `r0` is
 * preserved bit-for-bit).
 */
internal fun suspendAt(
    program: List<Instruction>,
    resumeIndex: Int,
    regs: Array<FluxValue>,
    gas: UInt,
    signals: SignalStore,
    futureReg: Int,
    debug: Boolean,
): SuspendState =
    SuspendState(
        program = stateProgram(program),
        resumeIndex = resumeIndex,
        registers = regs.copyOf(),
        gasRemaining = gas,
        signals = signals.snapshot(),
        futureReg = futureReg,
        debug = debug,
    )

/** Per-step telemetry (FLUX-059 pipeline): one `VmStep` event when a sink is attached. */
private fun emitStepTelemetry(
    instr: Instruction,
    regs: Array<FluxValue>,
    gas: UInt,
) {
    if (TelemetryBridge.sink == null) return
    TelemetryBridge.emit(
        TelemetryEvent.VmStep(
            bytecodeOffset = instr.offset,
            opcode = instr.opcode.byte.toUByte(),
            registers = regs.toList(),
            gasRemaining = gas,
        ),
    )
}

/** Re-serialises a decoded program back to its byte form for the suspend state. */
internal fun stateProgram(program: List<Instruction>): ByteArray {
    val out = ArrayList<Byte>(program.size * 4)
    for (instr in program) {
        out.add(instr.opcode.byte.toByte())
        for (b in instr.operands) out.add(b)
    }
    return out.toByteArray()
}

/**
 * Mutable per-dispatch allocation accumulator threaded through every
 * instruction. `ALLOC_RECORD`/`ALLOC_LIST` add `field_count * 8`; container
 * and string materializations charge the value's deep word size
 * ([valueWords], ADR-0060). When the running total crosses
 * [FluxBytecodeVM.MEMORY_CAP_BYTES] the mutator records `MEMORY_EXHAUSTED` so
 * the caller can fault — Appendix E §E.6's "16 MB pool" (the gas meter bounds
 * instructions, not allocation).
 *
 * @property allocated the running byte total for the current dispatch.
 */
internal class AllocationCounter(
    var allocated: Long,
) {
    /**
     * Adds [bytes] to the running total, clamping at [FluxBytecodeVM.MEMORY_CAP_BYTES]
     * so the value never overflows the host `Long`. Returns `true` when the
     * cap was exceeded (a `MEMORY_EXHAUSTED` fault).
     */
    public fun add(bytes: Long): Boolean {
        allocated = (allocated + bytes).coerceAtMost(FluxBytecodeVM.MEMORY_CAP_BYTES)
        return allocated >= FluxBytecodeVM.MEMORY_CAP_BYTES
    }
}
