package dev.flux.host.vm.debug

import dev.flux.host.vm.FluxValue

/**
 * DevTools bidirectional debug telemetry — the event/command model (spec §3, §4).
 *
 * Host-side mirror of `flux_ir_serde::TelemetryEvent` / `DebugCommand` (Appendix
 * D §D.12, ADR-0039). FLUX-088 slice 32 split the former monolith in two: this
 * file owns the *model* (the events DevTools consumes and the commands it sends)
 * and `TelemetryEncode.kt` owns the *wire codec* — the byte layout it produces is
 * bit-identical to `crates/flux-ir-serde/src/telemetry.rs` so the Rust dev server
 * decodes host frames without translation.
 *
 * Every call site that emits is guarded by `BuildConfig.DEBUG` (spec §3 Key
 * Principle 1: zero release impact).
 */

public sealed interface TelemetryEvent {
    /** Emitted after each VM instruction executes. */
    public data class VmStep(
        val bytecodeOffset: UInt,
        val opcode: UByte,
        val registers: List<FluxValue>,
        val gasRemaining: UInt,
    ) : TelemetryEvent

    /** Emitted when a signal's value changes. */
    public data class SignalWrite(
        val signalId: UInt,
        val oldValue: FluxValue,
        val newValue: FluxValue,
        val triggeredEffectIds: List<UInt>,
    ) : TelemetryEvent

    /** Emitted when the reconciler mutates a native view. */
    public data class ViewMutation(
        val nodeId: UInt,
        val nativeViewId: ULong,
        val parentId: UInt,
        val mutationKind: UByte,
        val frame: Rect?,
    ) : TelemetryEvent

    /** Emitted when a handler starts or finishes. */
    public data class HandlerInvocation(
        val handlerId: UInt,
        val isStart: Boolean,
        val gasUsed: UInt?,
    ) : TelemetryEvent

    /**
     * Emitted when the `Http` capability (FLUX-047) issues a request, so the
     * DevTools network inspector (FLUX-060) shows outbound traffic. Byte layout
     * matches `flux_ir_serde::TelemetryEvent::NetworkRequest` (tag `0x05`).
     */
    public data class NetworkRequest(
        val requestId: UInt,
        val method: String,
        val url: String,
        val body: String?,
        val capabilityId: UInt,
    ) : TelemetryEvent

    /**
     * Emitted when a pending `Http` request resolves, so the inspector can pair
     * it with its [NetworkRequest]. Byte layout matches
     * `flux_ir_serde::TelemetryEvent::NetworkResponse` (tag `0x06`).
     * [resultKind] is `0`=Pending, `1`=Ready, `2`=Error (ADR-0044 cell state).
     */
    public data class NetworkResponse(
        val requestId: UInt,
        val statusCode: UInt,
        val latencyMs: UInt,
        val body: String?,
        val resultKind: UByte,
    ) : TelemetryEvent
}

/** The `Http` capability id (FLUX-047) carried in [TelemetryEvent.NetworkRequest.capabilityId]. */
internal const val CAPABILITY_HTTP: UInt = 14u

/** A native view layout rectangle (device points). */
public data class Rect(
    val x: Double,
    val y: Double,
    val width: Double,
    val height: Double,
)

/** A control command sent DevTools → host (Appendix D §D.12 §2.3). */
public sealed interface DebugCommand {
    public data object Pause : DebugCommand

    public data object Resume : DebugCommand

    public data object Step : DebugCommand

    public data class SetBreakpoint(
        val bytecodeOffset: UInt,
    ) : DebugCommand

    public data class ClearBreakpoint(
        val bytecodeOffset: UInt,
    ) : DebugCommand

    public data object RequestSnapshot : DebugCommand
}

/**
 * A decoded `DebugCommand` frame (Appendix D §D.12, kind `0x11`, ADR-0039):
 * the command plus the echo `command_id` the DevTools client minted. The id
 * travels with the command so a future host reply can echo it verbatim; the
 * v1 wire contract defines no ack frame, so [DebugControl] carries the
 * command alone.
 */
public data class DebugCommandFrame(
    val commandId: UInt,
    val command: DebugCommand,
)

/** The DevTools → host command frame header kind (Appendix D §D.12, ADR-0039). */
internal const val FRAME_DEBUG_COMMAND: UByte = 0x11u

/** The `MAGIC` header for every Flux wire frame (Appendix D §D.1). */
internal const val MAGIC: UInt = 0x465C5558u

internal const val FRAME_TELEMETRY: UByte = 0x10u
