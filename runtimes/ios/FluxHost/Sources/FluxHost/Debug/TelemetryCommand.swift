//  TelemetryCommand.swift
//  The DevTools → host control-command union (Appendix D §D.12 §2.3),
//  extracted from `Telemetry.swift` (FLUX-088 slice 44). The host-side event
//  model lives in `Telemetry.swift`, the batching bridge in
//  `TelemetryBridge.swift`.

import Foundation

/// A control command sent DevTools → host (Appendix D §D.12 §2.3).
public enum DebugCommand: Equatable, Sendable {
    case pause
    case resume
    case step
    case setBreakpoint(bytecodeOffset: UInt32)
    case clearBreakpoint(bytecodeOffset: UInt32)
    case requestSnapshot

    /// Encodes this command into a full `DebugCommand` frame (kind `0x11`).
    func toFrameBytes(commandId: UInt32, version: UInt8 = 0x02) -> Data {
        var payload = Data()
        switch self {
        case .pause: payload.append(0x01)
        case .resume: payload.append(0x02)
        case .step: payload.append(0x03)
        case let .setBreakpoint(offset):
            payload.append(0x04)
            payload.append(contentsOf: offset.bytesLE())
        case let .clearBreakpoint(offset):
            payload.append(0x05)
            payload.append(contentsOf: offset.bytesLE())
        case .requestSnapshot: payload.append(0x06)
        }
        var data = Data()
        data.append(contentsOf: FluxTelemetryMagic.bytesLE())
        data.append(version)
        data.append(0x11) // FRAME_DEBUG_COMMAND
        data.append(contentsOf: commandId.bytesLE())
        data.append(contentsOf: UInt16(payload.count).bytesLE())
        data.append(payload)
        return data
    }
}


/// A decoded `DebugCommand` frame (Appendix D §D.12, kind `0x11`, ADR-0039):
/// the command plus the echo `command_id` the DevTools client minted. The id
/// travels with the command so a future host reply can echo it verbatim; the
/// v1 wire contract defines no ack frame (FLUX-062).
public struct DebugCommandFrame: Equatable, Sendable {
    /// Monotonic command identifier minted by the DevTools client.
    public let commandId: UInt32
    /// The decoded command.
    public let command: DebugCommand

    public init(commandId: UInt32, command: DebugCommand) {
        self.commandId = commandId
        self.command = command
    }
}
