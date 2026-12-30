package dev.flux.host.wire

import dev.flux.host.vm.debug.DebugCommand
import dev.flux.host.vm.debug.DebugCommandFrame
import dev.flux.host.vm.debug.FRAME_DEBUG_COMMAND

/**
 * The `0x11` DebugCommand decode arm (Appendix D §D.12, ADR-0039 / FLUX-062):
 * the DevTools → host control path the host previously rejected as an unknown
 * frame kind. One single-responsibility sibling per frame family (FLUX-088),
 * mirroring the Rust `telemetry/debug_command.rs`.
 *
 * Layout: `MAGIC(4) version(1) kind(1) command_id(4) payload_len(2) payload`,
 * the payload a single tag byte (`0x01`–`0x06`) plus the breakpoint offset
 * (u32) where the variant carries one — bit-identical to the Rust codec and
 * the Swift `FrameDeserializer` arm, and the exact inverse of the host-side
 * encoder `DebugCommand.toFrameBytes`.
 *
 * Commands are NOT tree frames: they decode through
 * [FrameDeserializer.deserializeDebugCommand] and drive [dev.flux.host.vm.debug.DebugControl],
 * never the shadow tree, so a stray command can never corrupt state
 * (the same host→server trust separation the devserver's audit §6.1 fix made).
 */

/**
 * Decodes a DevTools command frame, or raises [WireError] on a malformed one.
 *
 * The version byte is validated fail-closed like every other frame
 * (FLUX-050 / ADR-0056): a server speaking a protocol this host does not
 * implement surfaces an actionable error instead of a silent mis-decode.
 */
public fun FrameDeserializer.deserializeDebugCommand(bytes: ByteArray): DebugCommandFrame {
    val r = ByteReader(bytes)
    val magic = r.u32().toUInt()
    if (magic != MAGIC) {
        throw WireError("bad magic 0x%08X (expected 0x%08X)".format(magic.toLong(), MAGIC.toLong()))
    }
    val version = r.u8().toUByte()
    if (version !in SUPPORTED_VERSIONS) {
        throw WireError(
            String.format(
                "protocol version 0x%02X not supported by host (expected 0x%02X); update the host or the dev server",
                version.toInt(),
                PROTOCOL_VERSION.toInt(),
            ),
        )
    }
    val kind = r.u8().toUByte()
    if (kind != FRAME_DEBUG_COMMAND) {
        throw WireError("frame kind 0x%02X is not a DebugCommand".format(kind.toInt()))
    }
    val commandId = r.u32().toUInt()
    val payloadLen = r.u16()
    return decodeCommandPayload(ByteReader(r.bytes(payloadLen)), commandId)
}

/** Reads the command payload: one tag byte plus the breakpoint offset where carried. */
private fun decodeCommandPayload(
    payload: ByteReader,
    commandId: UInt,
): DebugCommandFrame {
    val command =
        when (payload.u8()) {
            0x01 -> DebugCommand.Pause
            0x02 -> DebugCommand.Resume
            0x03 -> DebugCommand.Step
            0x04 -> DebugCommand.SetBreakpoint(payload.u32().toUInt())
            0x05 -> DebugCommand.ClearBreakpoint(payload.u32().toUInt())
            0x06 -> DebugCommand.RequestSnapshot
            else -> throw WireError("unknown debug command tag in payload")
        }
    return DebugCommandFrame(commandId, command)
}
