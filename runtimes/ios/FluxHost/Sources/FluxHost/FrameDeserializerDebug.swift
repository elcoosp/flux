//  FrameDeserializerDebug.swift
//  The `0x11` DebugCommand decode arm (Appendix D §D.12, ADR-0039 /
//  FLUX-062): the DevTools → host control path the host previously rejected
//  as an unknown frame kind (a red WIRE banner per debugger command). One
//  single-responsibility sibling per frame family (FLUX-088), mirroring the
//  Rust `telemetry/debug_command.rs` and the Kotlin `FrameDeserializerDebug`.

import Foundation

extension FrameDeserializer {
    /// Decodes a DevTools command frame, or throws `WireError` on a malformed
    /// one.
    ///
    /// Layout: `MAGIC(4) version(1) kind(1) command_id(4) payload_len(2)`
    /// `payload` — the payload a single tag byte (`0x01`–`0x06`) plus the
    /// breakpoint offset (u32) where the variant carries one. Bit-identical to
    /// the Rust codec, the Kotlin decoder, and the inverse of the host-side
    /// encoder `DebugCommand.toFrameBytes`.
    ///
    /// Commands are NOT tree frames: they never reach `decode` (whose kind
    /// dispatch would reject them as unknown) and can never touch the shadow
    /// tree — the same host→server trust separation the devserver's audit §6.1
    /// fix made. The version byte is validated fail-closed like every other
    /// frame (FLUX-050 / ADR-0056).
    static func decodeDebugCommand(_ bytes: [UInt8]) throws -> DebugCommandFrame {
        var r = ByteReader(bytes)
        let rawMagic = try r.u32()
        guard rawMagic == FrameKind.magic else {
            throw WireError.badMagic(offset: 0, value: rawMagic)
        }
        let version = try r.u8()
        guard version >= Self.protocolVersionMin && version <= Self.protocolVersion else {
            throw WireError.unsupportedVersion(offset: 4, actual: version, expected: Self.protocolVersion)
        }
        let kind = try r.u8()
        guard kind == FrameKind.debugCommandByte else {
            throw WireError.unknownTag(offset: 5, tag: kind)
        }
        let commandId = try r.u32()
        let payloadLen = Int(try r.u16())
        let payload = try r.bytes(payloadLen)
        var p = ByteReader(payload)
        let tag = try p.u8()
        let command: DebugCommand
        switch tag {
        case 0x01: command = .pause
        case 0x02: command = .resume
        case 0x03: command = .step
        case 0x04: command = .setBreakpoint(bytecodeOffset: try p.u32())
        case 0x05: command = .clearBreakpoint(bytecodeOffset: try p.u32())
        case 0x06: command = .requestSnapshot
        default:
            throw WireError.unknownTag(offset: 12, tag: tag)
        }
        return DebugCommandFrame(commandId: commandId, command: command)
    }
}
