//  Flux048WebHostBridgeTests.swift
//  FLUX-048 — the WebView (cap 12) bridge seam on the dev registry: the three
//  ops delegate to the injected `NativeCapabilityHost`, whose default echoes
//  keep the headless contract deterministic (load → signal 82, evaluate → the
//  dispatched script, sendMessage → posted). CI runs this suite on the
//  simulator (`ios-check.yml`).

import XCTest
@testable import FluxHost

final class Flux048WebHostBridgeTests: XCTestCase {
    private func strRecord(_ id: UInt32) -> FluxValue {
        .record([(0, .str(id))])
    }

    func testWebviewLoadDevEchoKeepsSignal82Contract() throws {
        var signals = SignalGraph()
        let cell = try CapabilityRegistry.dev.lookup(12, 1)!(12, 1, strRecord(240), &signals)
        XCTAssertEqual(cell, 82, "WebView.load dev echo returns the signal-82 cell id")
        XCTAssertEqual(signals.read(82), .str(240), "the requested src lands in signal 82")
    }

    func testWebviewEvaluateDevEchoSurfacesTheDispatchedScript() throws {
        var signals = SignalGraph()
        let cell = try CapabilityRegistry.dev.lookup(12, 2)!(12, 2, strRecord(241), &signals)
        XCTAssertEqual(signals.read(cell), .str(241), "the headless echo resolves the cell with the exact script id")
    }

    func testWebviewSendMessageDevEchoResolvesPosted() throws {
        var signals = SignalGraph()
        let cell = try CapabilityRegistry.dev.lookup(12, 3)!(12, 3, strRecord(242), &signals)
        XCTAssertEqual(signals.read(cell), .bool(true), "the headless echo resolves the cell with posted=true")
    }

    func testWebviewEvaluateDevEchoRejectsNonStringArgument() throws {
        var signals = SignalGraph()
        XCTAssertThrowsError(try CapabilityRegistry.dev.lookup(12, 2)!(12, 2, .record([]), &signals)) { error in
            XCTAssertEqual((error as? VmError)?.kind, .typeMismatch, "the typed kind is typeMismatch")
        }
    }
}
