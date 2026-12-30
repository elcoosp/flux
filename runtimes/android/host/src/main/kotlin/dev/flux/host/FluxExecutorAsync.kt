package dev.flux.host

import dev.flux.host.signal.CellState
import dev.flux.host.vm.FluxBytecodeVM
import dev.flux.host.vm.FluxBytecodeVM.RunResult
import dev.flux.host.vm.FluxValue
import dev.flux.host.vm.VmErrorKind

/**
 * Resumable dispatch for [FluxExecutor] (FLUX-088 slice 14): the state root stays
 * in `FluxExecutor.kt`; this module owns the ADR-0044 resumable handler loop —
 * running a closure via `FluxBytecodeVM.runResumable` and settling every `AWAIT`
 * through the async resolver until `HALT` (ADR-0045 unified sync/async bridge).
 */

/**
 * Resumable handler dispatch (ADR-0044, MLP v2 async): runs [handlerId] with
 * [payload] via [FluxBytecodeVM.runResumable], and whenever the handler parks at
 * an `AWAIT`, resolves the future handle through the executor's asyncResolver and
 * resumes it until it reaches `HALT`. The final written signals drive the same
 * dirty-subset reconcile as the v1 dispatch.
 *
 * Must be called inside a coroutine on the reactive dispatcher (the live dispatch
 * launches it there). A `RunResult.Suspended` is transparent to the caller: the
 * handler appears to complete only once every `AWAIT` has settled.
 */
@MainThread
public suspend fun FluxExecutor.dispatchAsync(
    handlerId: UInt,
    payload: FluxValue = FluxValue.NullVal,
) {
    val closure = closureFor(handlerId) ?: return
    val initial =
        if (closure.instructions.isNotEmpty()) {
            FluxBytecodeVM.runResumable(
                closure.instructions,
                signals,
                payload,
                stringResolver,
                capabilities,
                permissions,
            )
        } else {
            FluxBytecodeVM.runResumable(
                closure.bytecode,
                signals,
                payload,
                stringResolver,
                capabilities,
                permissions,
            )
        }
    driveDebugAware(handlerId, initial)
}

/**
 * The resumable dispatch loop shared by [dispatchAsync] and the DevTools
 * debug-resume path (FLUX-062). Settles every `AWAIT` in turn until `HALT`;
 * a debug suspension ([SuspendState.debug]) is NOT an await — it parks the
 * continuation under [DebugControl] and returns, so `Resume` (or a
 * one-instruction `Step`) re-enters it from the parked state.
 *
 * Must be called inside a coroutine on the reactive dispatcher.
 */
internal suspend fun FluxExecutor.driveDebugAware(
    handlerId: UInt,
    current: RunResult,
) {
    var step = current
    // Settle every `AWAIT` in turn; the loop terminates at `HALT`. Binding `step`
    // (immutable) inside the `when` keeps the smart-cast valid despite reassigning
    // `step` (Kotlin cannot smart-cast a `var` that is written in a branch).
    while (true) {
        when (val run = step) {
            is RunResult.Halt -> {
                reconcile(run.outcome)
                return
            }
            is RunResult.Fault -> {
                // Handler faulted (e.g. divisor zero, OOB, type mismatch). The v1
                // `run` path reports this as `VmResult.Failure`; here it is terminal —
                // do not reconcile the shadow tree on a faulted handler.
                return
            }
            is RunResult.Suspended ->
                when {
                    // DevTools pause/step/breakpoint boundary (FLUX-062): park it
                    // locally — no future to resolve, no AwaitSuspend frame.
                    run.state.debug -> {
                        parkDebugContinuation(handlerId, run.state)
                        return
                    }
                    // Unified sync/async bridge (ADR-0045): resolve the result cell
                    // and re-enter the continuation.
                    else -> step = settleAwait(run.state)
                }
        }
    }
}

/**
 * Settles the result cell an `AWAIT` parked on and re-enters the continuation:
 * `futureReg` holds the register containing the result-cell signal id returned
 * by CALL_CAP. If the cell is `Ready` (sync cap) its value is already settled;
 * if `Pending` (async cap) the executor resolves the real future through
 * [asyncResolver], settles the cell, then resumes. `Error` cells resolve to
 * `null` (ADR-0045).
 */
internal suspend fun FluxExecutor.settleAwait(state: FluxBytecodeVM.SuspendState): RunResult {
    val cellId =
        when (val r = state.registers[state.futureReg]) {
            is FluxValue.IntVal -> r.value.toUInt()
            else ->
                throw dev.flux.host.vm
                    .VmError(VmErrorKind.TYPE_MISMATCH, state.resumeIndex.toUInt())
        }
    val resolved =
        when (signals.cellState(cellId)) {
            CellState.Ready -> signals.read(cellId) ?: FluxValue.NullVal
            CellState.Pending -> {
                val settled =
                    try {
                        asyncResolver.resolve(state.registers[state.futureReg])
                    } catch (e: Exception) {
                        FluxValue.NullVal
                    }
                signals.resolveCell(cellId, settled)
                settled
            }
            CellState.Error -> FluxValue.NullVal
        }
    return FluxBytecodeVM.resume(
        state,
        signals,
        resolved,
        stringResolver,
        capabilities,
        permissions,
    )
}
