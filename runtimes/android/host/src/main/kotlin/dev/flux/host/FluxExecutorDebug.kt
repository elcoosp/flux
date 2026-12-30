package dev.flux.host

import dev.flux.host.vm.FluxBytecodeVM
import dev.flux.host.vm.FluxValue
import dev.flux.host.vm.debug.DebugCommand
import dev.flux.host.vm.debug.DebugControl
import dev.flux.host.vm.debug.TelemetryBridge
import dev.flux.host.vm.debug.TelemetryEvent
import dev.flux.host.wire.FrameDeserializer
import dev.flux.host.wire.WireError
import dev.flux.host.wire.deserializeDebugCommand
import kotlinx.coroutines.launch

/**
 * DevTools execution-control glue for [FluxExecutor] (FLUX-062): the state root
 * stays in `FluxExecutor.kt`; this module owns the host-side consumer of the
 * `0x11` `DebugCommand` frames (ADR-0039) — routing dispatches through the
 * resumable path while a debugger is attached, parking the debug-suspended
 * continuations the interpreter returns, and emitting the ADR-0042 base-state
 * snapshot a `RequestSnapshot` asks for through the existing telemetry path.
 *
 * Release impact is zero: every entry point short-circuits on
 * [DebugControl.enabled], which stays `false` until a decoded command arrives
 * (ADR-0040's nullable-sink cost model).
 */

/**
 * Routes a dispatch through the resumable path when a debugger is attached,
 * returning `true` when handled. A paused run must park at its instruction
 * boundary — the v1 `run` path has no suspend concept and would surface the
 * DevTools suspension as a bogus `INVALID_DISPATCH` — while detached this is
 * a single boolean read ([DebugControl.enabled], ADR-0040's cost model).
 */
internal fun FluxExecutor.dispatchDebugAware(
    handlerId: UInt,
    payload: FluxValue,
): Boolean {
    if (!DebugControl.enabled) return false
    reactiveScope.launch { dispatchAsync(handlerId, payload) }
    return true
}

/**
 * Re-enters a parked debug continuation: resumes [state] with its captured
 * `r0` (so a pause freezes the register file bit-for-bit) and drives the
 * result through the shared debug-aware loop, which re-parks on the next
 * pause/step/breakpoint boundary.
 *
 * Must be called on the reactive dispatcher — the parked closure launches
 * there, mirroring how [dispatchAsync] confines itself (R-graph).
 */
internal suspend fun FluxExecutor.resumeDebugContinuation(
    handlerId: UInt,
    state: FluxBytecodeVM.SuspendState,
) {
    val resumed =
        FluxBytecodeVM.resume(
            state,
            signals,
            state.registers[0],
            stringResolver,
            capabilities,
            permissions,
        )
    driveDebugAware(handlerId, resumed)
}

/**
 * Parks a debug-suspended continuation under [DebugControl]: [Resume] (or the
 * one-instruction `Step`) drains it back onto the reactive dispatcher. The
 * closure captures the executor's signal store, resolver and capability
 * registry — exactly the context [FluxBytecodeVM.resume] needs — so nothing
 * global is threaded through the gate.
 */
internal fun FluxExecutor.parkDebugContinuation(
    handlerId: UInt,
    state: FluxBytecodeVM.SuspendState,
) {
    DebugControl.park {
        reactiveScope.launch { resumeDebugContinuation(handlerId, state) }
    }
}

/**
 * Re-emits the current signal cells as `SignalWrite` telemetry (old value
 * `Null` → current) and flushes — the ADR-0042 "base-state snapshot through
 * the existing telemetry path" a `RequestSnapshot` command asks for. The
 * DevTools time-travel store replays them onto a fresh base without any new
 * wire variant.
 *
 * Inert when no telemetry sink is attached (release): [TelemetryBridge.emit]
 * queues and [TelemetryBridge.flush] no-ops without a receiver, mirroring the
 * ADR-0040 zero-release-impact model.
 */
internal fun FluxExecutor.emitStateSnapshot() {
    for ((id, value) in signals.snapshot()) {
        TelemetryBridge.emit(
            TelemetryEvent.SignalWrite(
                signalId = id,
                oldValue = FluxValue.NullVal,
                newValue = value,
                triggeredEffectIds = emptyList(),
            ),
        )
    }
    TelemetryBridge.flush()
}

/**
 * Decodes a raw `0x11` frame and applies it to the VM execution gate. A
 * malformed command surfaces as a [FluxError] banner (same contract as a
 * malformed tree frame) instead of throwing through the transport.
 *
 * `RequestSnapshot` is answered HERE (this executor owns the signal store):
 * the ADR-0042 base-state emission through the existing telemetry path, so
 * the DevTools time-travel store gains a fresh replay base without any new
 * wire variant.
 *
 * Must be called on the reactive dispatcher (see [receiveFrameBytes]).
 */
internal fun FluxExecutor.applyDebugCommand(bytes: ByteArray) {
    val frame =
        try {
            FrameDeserializer.deserializeDebugCommand(bytes)
        } catch (e: WireError) {
            onError?.invoke(FluxError(kind = FluxErrorKind.WIRE, message = e.message ?: "wire decode error"))
            return
        }
    if (frame.command == DebugCommand.RequestSnapshot) {
        emitStateSnapshot()
        return
    }
    DebugControl.apply(frame.command)
}

/** Whether [bytes] carries the `0x11` command kind in its header (Appendix D §D.1: kind at offset 5). */
internal fun isDebugCommandFrame(bytes: ByteArray): Boolean =
    bytes.size >= 6 && bytes[5].toInt() and 0xFF == FrameDeserializer.FRAME_DEBUG_COMMAND.toInt()
