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
    var current =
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
    // Settle every `AWAIT` in turn; the loop terminates at `HALT`. Binding `step`
    // (immutable) inside the `when` keeps the smart-cast valid despite reassigning
    // `current` (Kotlin cannot smart-cast a `var` that is written in a branch).
    while (true) {
        when (val step = current) {
            is RunResult.Halt -> {
                reconcile(step.outcome)
                return
            }
            is RunResult.Fault -> {
                // Handler faulted (e.g. divisor zero, OOB, type mismatch). The v1
                // `run` path reports this as `VmResult.Failure`; here it is terminal —
                // do not reconcile the shadow tree on a faulted handler.
                return
            }
            is RunResult.Suspended -> {
                // Unified sync/async bridge (ADR-0045): `futureReg` holds the register
                // containing the result-cell signal id returned by CALL_CAP. If the cell
                // is `Ready` (sync cap) its value is already settled; if `Pending` (async
                // cap) the executor resolves the real future through `asyncResolver`,
                // settles the cell, then resumes. `Error` cells resolve to `null`.
                val cellId =
                    when (val r = step.state.registers[step.state.futureReg]) {
                        is FluxValue.IntVal -> r.value.toUInt()
                        else ->
                            throw dev.flux.host.vm
                                .VmError(VmErrorKind.TYPE_MISMATCH, step.state.resumeIndex.toUInt())
                    }
                val resolved =
                    when (signals.cellState(cellId)) {
                        CellState.Ready -> signals.read(cellId) ?: FluxValue.NullVal
                        CellState.Pending -> {
                            val settled =
                                try {
                                    asyncResolver.resolve(step.state.registers[step.state.futureReg])
                                } catch (e: Exception) {
                                    FluxValue.NullVal
                                }
                            signals.resolveCell(cellId, settled)
                            settled
                        }
                        CellState.Error -> FluxValue.NullVal
                    }
                current =
                    FluxBytecodeVM.resume(
                        step.state,
                        signals,
                        resolved,
                        stringResolver,
                        capabilities,
                        permissions,
                    )
            }
        }
    }
}
