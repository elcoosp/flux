//  DebugCommandDecoderTests.swift
//  FLUX-062: the `0x11` DebugCommand decode arm (Appendix D §D.12, ADR-0039) —
//  the wire half of the DevTools → host control path. The host previously
//  rejected this frame kind as unknown (a red WIRE banner per command); the
//  decoder must round-trip every command variant bit-for-bit against the
//  host-side encoder (`DebugCommand.toFrameBytes`, the same layout the Rust
//  `flux-ir-serde` codec and the Kotlin decoder use) and fail closed on a
//  malformed or foreign frame exactly like the tree-frame decoder
//  (FLUX-050 / ADR-0056).

import XCTest

@testable import FluxHost

final class DebugCommandDecoderTests: XCTestCase {
    private let version = FrameDeserializer.protocolVersion

    private func encoded(_ command: DebugCommand, commandId: UInt32, version: UInt8) -> [UInt8] {
        [UInt8](command.toFrameBytes(commandId: commandId, version: version))
    }

    func testRoundTripsEveryCommandVariant() {
        let commands: [(UInt32, DebugCommand)] = [
            (1, .pause),
            (2, .resume),
            (3, .step),
            (4, .setBreakpoint(bytecodeOffset: 24)),
            (5, .clearBreakpoint(bytecodeOffset: 40)),
            (6, .requestSnapshot),
        ]
        for (commandId, command) in commands {
            let bytes = encoded(command, commandId: commandId, version: version)
            XCTAssertEqual(bytes[5], FrameKind.debugCommandByte, "header kind must be 0x11")
            let decoded = try? FrameDeserializer.decodeDebugCommand(bytes)
            XCTAssertEqual(decoded, DebugCommandFrame(commandId: commandId, command: command))
        }
    }

    func testRejectsAnUnknownCommandTag() {
        var bytes = encoded(.pause, commandId: 1, version: version)
        XCTAssertEqual(bytes[12], 0x01, "the payload tag byte sits right after the 12-byte header")
        bytes[12] = 0x07
        XCTAssertThrowsError(try FrameDeserializer.decodeDebugCommand(bytes))
    }

    func testRejectsANonCommandFrameKind() {
        var bytes = encoded(.pause, commandId: 1, version: version)
        bytes[5] = 0x10 // Telemetry: a Host → Server frame, never valid DevTools → host
        XCTAssertThrowsError(try FrameDeserializer.decodeDebugCommand(bytes))
    }

    func testRejectsAnUnsupportedProtocolVersionFailClosed() {
        let bytes = encoded(.pause, commandId: 1, version: 0x01)
        XCTAssertThrowsError(try FrameDeserializer.decodeDebugCommand(bytes))
    }

    func testGateApplyRecordsTheDebuggerAndBreakpoints() {
        fluxDebugGate.reset()
        XCTAssertFalse(fluxDebugGate.enabled)
        fluxDebugGate.apply(.setBreakpoint(bytecodeOffset: 10))
        XCTAssertTrue(fluxDebugGate.enabled, "the first command arms the gate")
        XCTAssertTrue(fluxDebugGate.suspendBefore(10), "the breakpoint offset suspends")
        XCTAssertFalse(fluxDebugGate.suspendBefore(11), "other offsets run free")
        fluxDebugGate.apply(.clearBreakpoint(bytecodeOffset: 10))
        XCTAssertFalse(fluxDebugGate.suspendBefore(10), "a cleared offset runs free again")
        fluxDebugGate.reset()
    }
}
