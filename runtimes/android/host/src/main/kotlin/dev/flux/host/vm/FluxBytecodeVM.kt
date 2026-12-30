package dev.flux.host.vm

/**
 * The native Kotlin Flux bytecode VM, a faithful port of the Rust
 * `flux-vm-ref` oracle (FLUX-005) so the Android host agrees with the Swift and
 * Rust runtimes on every golden ISA vector under `/tests/isa-vectors/`.
 *
 * The semantics incorporate ADR-0021 (`HALT` is free), ADR-0022 (lengths from
 * the width table), ADR-0023 (integer `DIV`/`MOD` by zero raises `DivByZero`;
 * float `DIV` by zero is IEEE `±inf`), and ADR-0024 (`GET_FIELD` on `Null`
 * raises `NullDereference`, other non-records raise `TypeMismatch`).
 *
 * The VM is the heart of the host-authoritative state model (ADR-0002): taps
 * are evaluated locally, producing signals that [SignalGraph] propagates to
 * native view mutations — no dev-server round trip per tap.
 *
 * FLUX-088 layout: this file keeps the public vocabulary and the entry points;
 * the shared interpreter tail lives in `Interp.kt`, the opcode families in
 * `Ops{Arith,Compare,Control,Memory,String,Capability}.kt`, and the per-step
 * dispatch in `StepDispatch.kt` — the same module map as the oracle's
 * `crates/flux-vm-ref/src/vm/`.
 */
public object FluxBytecodeVM {
    /** Handler entry gas budget (Appendix E §E.3; mirrored into r15). */
    public const val ENTRY_GAS: UInt = 100_000u

    /** Per-dispatch allocation ceiling: 16 MiB (ADR-0015 / §NFR-SEC-003). */
    public const val MEMORY_CAP_BYTES: Long = 16_000_000L

    /**
     * The captured continuation of a suspended handler (ADR-0044, MLP v2 async).
     *
     * The VM is a flat register machine with no call stack, so a suspend is exactly its
     * live interpreter state: the resume program index, the register file, the remaining
     * gas, and the snapshot of signal cells written before the `AWAIT`. [resume] re-enters
     * the interpreter at [resumeIndex] with the delivered value placed in `r0`.
     */
    public data class SuspendState(
        val program: ByteArray,
        val resumeIndex: Int,
        val registers: Array<FluxValue>,
        val gasRemaining: UInt,
        val signals: List<Pair<UInt, FluxValue>>,
        /**
         * The register holding the awaited future handle at suspension. The executor
         * reads [registers][futureReg] to obtain the future to resolve (ADR-0044).
         * A DevTools pause/step/breakpoint suspension ([debug] = `true`, FLUX-062)
         * has no future; it carries [AWAIT_NO_FUTURE_REG] and is parked by the
         * executor instead of settled through the async bridge.
         */
        val futureReg: Int,
        /** `true` = a DevTools pause/step/breakpoint boundary (FLUX-062), not an `AWAIT`. */
        val debug: Boolean = false,
    )

    /** The result of a resumable handler dispatch (ADR-0044). */
    public sealed interface RunResult {
        /** The handler suspended at an `AWAIT`; resume it with [resume]. */
        public data class Suspended(
            val state: SuspendState,
        ) : RunResult

        /** Terminal success carrying the final [VmOutcome]. */
        public data class Halt(
            val outcome: VmOutcome,
        ) : RunResult

        /** Terminal fault: the handler threw [VmErrorKind] at [offset] (Rust oracle returns `Err`). */
        public data class Fault(
            val kind: VmErrorKind,
            val offset: UInt,
        ) : RunResult
    }

    /**
     * Runs [bytecode] to completion against [signals], with [payload] in `r0`.
     *
     * v1 entry point: v1 handlers never emit `AWAIT`, so this always returns
     * [VmResult.Success]. It delegates to the shared interpreter tail; an `AWAIT` there
     * is converted into a [VmResult.Failure] (the v1 model has no suspend concept).
     */
    public fun run(
        bytecode: ByteArray,
        signals: SignalStore,
        payload: FluxValue,
        strings: StringResolver = DecimalStringResolver,
        capabilities: CapabilityRegistry = CapabilityRegistry.default(),
        permissions: PermissionChecker = AllowAllPermissionChecker,
    ): VmResult {
        val program =
            try {
                Decoder.decodeProgram(bytecode)
            } catch (e: VmError) {
                return VmResult.Failure(e.kind, e.offset)
            }
        val offsets: List<UInt> = program.map { it.offset }
        val regs = Array<FluxValue>(16) { FluxValue.NullVal }
        regs[0] = payload
        regs[15] = FluxValue.IntVal(ENTRY_GAS.toLong())

        return when (val tail = execTail(program, offsets, signals, 0, regs, ENTRY_GAS, strings, capabilities, permissions)) {
            is RunResult.Halt -> VmResult.Success(tail.outcome)
            is RunResult.Suspended ->
                VmResult.Failure(VmErrorKind.INVALID_DISPATCH, tail.state.resumeIndex.toUInt())
            is RunResult.Fault -> VmResult.Failure(tail.kind, tail.offset)
        }
    }

    /**
     * Runs [bytecode] with resumable semantics, returning either a final [VmOutcome] or a
     * [RunResult.Suspended] continuation at the first `AWAIT` (ADR-0044). v2 entry point.
     */
    public fun runResumable(
        bytecode: ByteArray,
        signals: SignalStore,
        payload: FluxValue,
        strings: StringResolver = DecimalStringResolver,
        capabilities: CapabilityRegistry = CapabilityRegistry.default(),
        permissions: PermissionChecker = AllowAllPermissionChecker,
    ): RunResult {
        val program =
            try {
                Decoder.decodeProgram(bytecode)
            } catch (e: VmError) {
                return RunResult.Halt(VmOutcome(emptyList(), Array(16) { FluxValue.NullVal }, 0u))
            }
        val offsets: List<UInt> = program.map { it.offset }
        val regs = Array<FluxValue>(16) { FluxValue.NullVal }
        regs[0] = payload
        regs[15] = FluxValue.IntVal(ENTRY_GAS.toLong())
        return execTail(program, offsets, signals, 0, regs, ENTRY_GAS, strings, capabilities, permissions)
    }

    /**
     * Runs an already-decoded [program] with resumable semantics (R3). Mirrors
     * [runResumable] but skips the decode step; the executor passes the cache it
     * built at registration so a tap never re-decodes. Equivalent to
     * `runResumable(bytecode:)` for a [program] decoded from the same bytecode.
     */
    public fun runResumable(
        program: List<Instruction>,
        signals: SignalStore,
        payload: FluxValue,
        strings: StringResolver = DecimalStringResolver,
        capabilities: CapabilityRegistry = CapabilityRegistry.default(),
        permissions: PermissionChecker = AllowAllPermissionChecker,
    ): RunResult {
        val offsets: List<UInt> = program.map { it.offset }
        val regs = Array<FluxValue>(16) { FluxValue.NullVal }
        regs[0] = payload
        regs[15] = FluxValue.IntVal(ENTRY_GAS.toLong())
        return execTail(program, offsets, signals, 0, regs, ENTRY_GAS, strings, capabilities, permissions)
    }

    /**
     * Runs an already-decoded [program] to completion (R3). The executor caches
     * the decoded `List<Instruction>` per handler at registration and passes it
     * here so a tap never re-decodes bytecode it already decoded once. Equivalent
     * to [run] for a [program] produced by [Decoder.decodeProgram] from the same
     * bytecode. Decode failures are handled by the caller's bytecode overload.
     */
    public fun run(
        program: List<Instruction>,
        signals: SignalStore,
        payload: FluxValue,
        strings: StringResolver = DecimalStringResolver,
        capabilities: CapabilityRegistry = CapabilityRegistry.default(),
        permissions: PermissionChecker = AllowAllPermissionChecker,
    ): VmResult {
        val offsets: List<UInt> = program.map { it.offset }
        val regs = Array<FluxValue>(16) { FluxValue.NullVal }
        regs[0] = payload
        regs[15] = FluxValue.IntVal(ENTRY_GAS.toLong())
        return when (
            val tail = execTail(
                program, offsets, signals, 0, regs, ENTRY_GAS, strings, capabilities, permissions
            )
        ) {
            is RunResult.Halt -> VmResult.Success(tail.outcome)
            is RunResult.Suspended ->
                VmResult.Failure(VmErrorKind.INVALID_DISPATCH, tail.state.resumeIndex.toUInt())
            is RunResult.Fault -> VmResult.Failure(tail.kind, tail.offset)
        }
    }

    /**
     * Continues a suspended handler (ADR-0044), delivering [value] as the awaited result.
     * Replays the captured signal writes, then re-enters the interpreter at [state.resumeIndex]
     * with [value] in `r0`.
     */
    public fun resume(
        state: SuspendState,
        signals: SignalStore,
        value: FluxValue,
        strings: StringResolver = DecimalStringResolver,
        capabilities: CapabilityRegistry = CapabilityRegistry.default(),
        permissions: PermissionChecker = AllowAllPermissionChecker,
    ): RunResult {
        for ((id, v) in state.signals) {
            signals.write(id, v)
        }
        val program =
            try {
                Decoder.decodeProgram(state.program)
            } catch (e: VmError) {
                return RunResult.Halt(VmOutcome(emptyList(), Array(16) { FluxValue.NullVal }, 0u))
            }
        val offsets: List<UInt> = program.map { it.offset }
        val regs = state.registers.copyOf()
        regs[0] = value
        return execTail(program, offsets, signals, state.resumeIndex, regs, state.gasRemaining, strings, capabilities, permissions)
    }
}
