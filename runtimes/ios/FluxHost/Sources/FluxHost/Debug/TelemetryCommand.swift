//  TelemetryCommand.swift
//  The DevTools → host control-command union (Appendix D §D.12 §2.3),
//  extracted from `Telemetry.swift` (FLUX-088 slice 44). The host-side event
//  model lives in `Telemetry.swift`, the batching bridge in
//  `TelemetryBridge.swift`.

import Foundation

/// A control command sent DevTools → host (Appendix D §D.12 §2.3).
public enum DebugCommand {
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
