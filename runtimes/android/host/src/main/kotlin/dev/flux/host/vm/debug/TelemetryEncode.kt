package dev.flux.host.vm.debug

import dev.flux.host.vm.FluxValue
import java.io.ByteArrayOutputStream

/**
 * Wire encoding for the DevTools debug channel (Appendix D §D.12, ADR-0039).
 *
 * FLUX-088 slice 32: the byte-layout half of the former `Telemetry.kt` monolith.
 * The event/command *model* stays in `Telemetry.kt`; this file owns the frame
 * codec — the little-endian primitive writers, the `FluxValue` blob encoding and
 * the length-prefixed `Telemetry`/`DebugCommand` frame builders. The byte layout
 * produced here is bit-identical to `crates/flux-ir-serde/src/telemetry.rs` so
 * the Rust dev server decodes host frames without translation — pinned
 * byte-for-byte by `TelemetryNetworkTest` and by the `TelemetrySplitGateTest`
 * seam test.
 */

// FRAME_DEBUG_COMMAND (0x11) lives in `Telemetry.kt` next to the command model
// it names — the decoder sibling (`FrameDeserializerDebug`) reads the same constant.

/** Encodes a raw `UInt` little-endian into [out] (Appendix D §D.5 integer rule). */
private fun writeUIntLE0(
    out: ByteArrayOutputStream,
    v: UInt,
) {
    val x = v.toInt()
    out.write(x and 0xFF)
    out.write((x ushr 8) and 0xFF)
    out.write((x ushr 16) and 0xFF)
    out.write((x ushr 24) and 0xFF)
}

/** Encodes a raw `UShort` little-endian into [out]. */
private fun writeUShortLE0(
    out: ByteArrayOutputStream,
    v: UShort,
) {
    out.write((v.toInt() and 0xFF))
    out.write((v.toInt() ushr 8) and 0xFF)
}

/** Encodes a raw `Long` little-endian into [out]. */
private fun writeLongLE0(
    out: ByteArrayOutputStream,
    v: Long,
) {
    var x = v
    repeat(8) {
        out.write((x.toInt() and 0xFF))
        x = x shr 8
    }
}

internal fun ByteArrayOutputStream.writeUIntLE(v: UInt) = writeUIntLE0(this, v)

internal fun ByteArrayOutputStream.writeUShortLE(v: UShort) = writeUShortLE0(this, v)

private fun ByteArrayOutputStream.writeLongLE(v: Long) = writeLongLE0(this, v)

/**
 * Encodes a [FluxValue] into [out] per Appendix D §D.5: one tag byte followed by
 * the value's payload (little-endian integers, length-prefixed strings/collections).
 */
private fun encodeValue(
    value: FluxValue,
    out: ByteArrayOutputStream,
) {
    when (value) {
        FluxValue.NullVal -> out.write(0x00)
        is FluxValue.IntVal -> {
            out.write(0x01)
            out.writeLongLE(value.value)
        }
        is FluxValue.FloatVal -> {
            out.write(0x02)
            out.writeLongLE(value.value.toBits())
        }
        is FluxValue.BoolVal -> {
            out.write(0x03)
            out.write(if (value.value) 1 else 0)
        }
        is FluxValue.StrVal -> {
            out.write(0x04)
            out.writeUIntLE(value.id)
        }
        is FluxValue.HandlerRefVal -> {
            out.write(0x05)
            out.writeUIntLE(value.handlerId)
        }
        is FluxValue.ListVal -> encodeListVal(value, out)
        is FluxValue.RecordVal -> encodeRecordVal(value, out)
    }
}

/** Encodes a list value: tag `0x06`, `u16` item count, then each item recursively. */
private fun encodeListVal(
    value: FluxValue.ListVal,
    out: ByteArrayOutputStream,
) {
    out.write(0x06)
    out.writeUShortLE(value.items.size.toUShort())
    for (item in value.items) encodeValue(item, out)
}

/** Encodes a record value: tag `0x07`, `u16` field count, then `(index, value)` pairs. */
private fun encodeRecordVal(
    value: FluxValue.RecordVal,
    out: ByteArrayOutputStream,
) {
    out.write(0x07)
    out.writeUShortLE(value.fields.size.toUShort())
    for (field in value.fields) {
        out.writeUShortLE(field.index)
        encodeValue(field.value, out)
    }
}

/** Encodes a UTF-8 string as a little-endian `u16` length prefix + bytes (matches Rust `encode_str`). */
private fun encodeStr(
    out: ByteArrayOutputStream,
    value: String,
) {
    val bytes = value.toByteArray(Charsets.UTF_8)
    out.writeUShortLE(bytes.size.toUShort())
    out.write(bytes)
}

/** Body tag `0x01`: bytecode offset, opcode, the first 16 registers, remaining gas. */
private fun encodeVmStepBody(
    event: TelemetryEvent.VmStep,
    body: ByteArrayOutputStream,
) {
    body.write(0x01)
    body.writeUIntLE(event.bytecodeOffset)
    body.write(event.opcode.toInt())
    for (reg in event.registers.take(16)) encodeValue(reg, body)
    body.writeUIntLE(event.gasRemaining)
}

/** Body tag `0x02`: signal id, old value, new value, the triggered effect ids. */
private fun encodeSignalWriteBody(
    event: TelemetryEvent.SignalWrite,
    body: ByteArrayOutputStream,
) {
    body.write(0x02)
    body.writeUIntLE(event.signalId)
    encodeValue(event.oldValue, body)
    encodeValue(event.newValue, body)
    body.writeUShortLE(event.triggeredEffectIds.size.toUShort())
    for (effect in event.triggeredEffectIds) body.writeUIntLE(effect)
}

/** Body tag `0x03`: node id, native view id, mutation kind, optional frame rect. */
private fun encodeViewMutationBody(
    event: TelemetryEvent.ViewMutation,
    body: ByteArrayOutputStream,
) {
    body.write(0x03)
    body.writeUIntLE(event.nodeId)
    writeULongLE(body, event.nativeViewId)
    body.write(event.mutationKind.toInt())
    if (event.frame != null) {
        body.write(0x01)
        writeDoubleBitsLE(body, event.frame.x)
        writeDoubleBitsLE(body, event.frame.y)
        writeDoubleBitsLE(body, event.frame.width)
        writeDoubleBitsLE(body, event.frame.height)
    } else {
        body.write(0x00)
    }
}

/** Body tag `0x04`: handler id, start/finish flag, optional gas used. */
private fun encodeHandlerInvocationBody(
    event: TelemetryEvent.HandlerInvocation,
    body: ByteArrayOutputStream,
) {
    body.write(0x04)
    body.writeUIntLE(event.handlerId)
    body.write(if (event.isStart) 1 else 0)
    if (event.gasUsed != null) {
        body.write(0x01)
        body.writeUIntLE(event.gasUsed)
    } else {
        body.write(0x00)
    }
}

/** Body tag `0x05` (FLUX-060): request id, method, url, optional body, capability id. */
private fun encodeNetworkRequestBody(
    event: TelemetryEvent.NetworkRequest,
    body: ByteArrayOutputStream,
) {
    body.write(0x05)
    body.writeUIntLE(event.requestId)
    encodeStr(body, event.method)
    encodeStr(body, event.url)
    if (event.body != null) {
        body.write(0x01)
        encodeStr(body, event.body)
    } else {
        body.write(0x00)
    }
    body.writeUIntLE(event.capabilityId)
}

/** Body tag `0x06` (FLUX-060): request id, status, latency, optional body, cell state. */
private fun encodeNetworkResponseBody(
    event: TelemetryEvent.NetworkResponse,
    body: ByteArrayOutputStream,
) {
    body.write(0x06)
    body.writeUIntLE(event.requestId)
    body.writeUShortLE(event.statusCode.toUShort())
    body.writeUIntLE(event.latencyMs)
    if (event.body != null) {
        body.write(0x01)
        encodeStr(body, event.body)
    } else {
        body.write(0x00)
    }
    body.write(event.resultKind.toInt())
}

/** Encodes this event as a length-prefixed union body (no frame header). */
internal fun TelemetryEvent.encodeBody(out: ByteArrayOutputStream) {
    val body = ByteArrayOutputStream()
    when (this) {
        is TelemetryEvent.VmStep -> encodeVmStepBody(this, body)
        is TelemetryEvent.SignalWrite -> encodeSignalWriteBody(this, body)
        is TelemetryEvent.ViewMutation -> encodeViewMutationBody(this, body)
        is TelemetryEvent.HandlerInvocation -> encodeHandlerInvocationBody(this, body)
        is TelemetryEvent.NetworkRequest -> encodeNetworkRequestBody(this, body)
        is TelemetryEvent.NetworkResponse -> encodeNetworkResponseBody(this, body)
    }
    // Length-prefix (u32 LE) the body, back-patched at the front.
    val bytes = body.toByteArray()
    writeUIntLE0(out, bytes.size.toUInt())
    out.write(bytes)
}

private fun writeULongLE(
    out: ByteArrayOutputStream,
    v: ULong,
) {
    var x = v
    repeat(8) {
        out.write((x.toInt() and 0xFF))
        x = x shr 8
    }
}

private fun writeDoubleBitsLE(
    out: ByteArrayOutputStream,
    v: Double,
) = writeLongLE0(out, v.toBits())

/** Encodes this event into a full `Telemetry` frame (Appendix D §D.12). */
public fun TelemetryEvent.toFrameBytes(version: UByte = 0x02u): ByteArray {
    val out = ByteArrayOutputStream()
    out.writeUIntLE(MAGIC)
    out.write(version.toInt())
    out.write(FRAME_TELEMETRY.toInt())
    out.writeUShortLE(1u)
    this.encodeBody(out)
    return out.toByteArray()
}

/** Encodes this command into a full `DebugCommand` frame (kind `0x11`). */
public fun DebugCommand.toFrameBytes(
    commandId: UInt,
    version: UByte = 0x01u,
): ByteArray {
    val payload = ByteArrayOutputStream()
    when (this) {
        DebugCommand.Pause -> payload.write(0x01)
        DebugCommand.Resume -> payload.write(0x02)
        DebugCommand.Step -> payload.write(0x03)
        is DebugCommand.SetBreakpoint -> {
            payload.write(0x04)
            payload.writeUIntLE(bytecodeOffset)
        }
        is DebugCommand.ClearBreakpoint -> {
            payload.write(0x05)
            payload.writeUIntLE(bytecodeOffset)
        }
        DebugCommand.RequestSnapshot -> payload.write(0x06)
    }
    val out = ByteArrayOutputStream()
    out.writeUIntLE(MAGIC)
    out.write(version.toInt())
    out.write(FRAME_DEBUG_COMMAND.toInt())
    out.writeUIntLE(commandId)
    out.writeUShortLE(payload.size().toUShort())
    out.write(payload.toByteArray())
    return out.toByteArray()
}
