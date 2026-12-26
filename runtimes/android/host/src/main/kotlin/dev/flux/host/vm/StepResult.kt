package dev.flux.host.vm

/**
 * Control-flow result of executing one instruction (FLUX-088: the vocabulary
 * type of the [executeInstruction] dispatcher in `StepDispatch.kt`).
 *
 * @property index the program index to jump to (only meaningful for [JumpTo]).
 */
internal sealed interface StepResult {
    /** Execution should advance to the next instruction. */
    data object Proceed : StepResult

    /** Execution should jump to [index] in the program. */
    data class JumpTo(
        val index: Int,
    ) : StepResult

    /**
     * Execution should suspend at [resumeIndex] (the program index of the instruction
     * after `AWAIT`), capturing the live registers/gas. The VM parks and returns a
     * `RunResult.Suspended` continuation to the executor (ADR-0044).
     */
    data class Suspend(
        val resumeIndex: Int,
        val futureReg: Int,
    ) : StepResult
}
