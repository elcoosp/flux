//
//  ErrorOverlayTests.swift
//  FLUX-028 — the on-device overlay renders the message, the highlighted
//  `.flux` range and the dispatch stack for a `FluxError` with a known span.
//
//  Drives the real `FluxErrorOverlay` — the SwiftUI view `FluxAppMain` mounts
//  when `executor.onError` fires — with an injected fault, mirroring
//  `ErrorOverlayModelTest` on Android with the same fixture so the two hosts
//  render the same strings (ADR-0057 §2, one visual language).
//

import SwiftUI
import XCTest

@testable import FluxHost
@testable import FluxApp

@MainActor
final class ErrorOverlayTests: XCTestCase {
    /// The shape `FluxExecutor.lastFluxError` produces for a VM fault in a
    /// handler whose wire `ClosureRef` carried a span and an ADR-0057 excerpt.
    private func vmFault() -> FluxError {
        FluxError(
            message: "TYPE_MISMATCH during handler #7 — at: Text(count)",
            kind: .vm,
            span: SourceSpan(fileID: 3, line: 12, column: 5),
            excerpt: FluxErrorExcerpt(path: "src/Counter.flux", line: 12, column: 5, snippet: "    Text(count)"),
            callSites: ["Counter.onClick @src/Counter.flux:12", "dispatch(handler #7)"]
        )
    }

    func testOverlayRendersMessageHighlightedRangeAndStack() {
        let model = FluxErrorOverlay(error: vmFault()).model

        XCTAssertEqual(model.message, "TYPE_MISMATCH during handler #7 — at: Text(count)")
        // The server-computed excerpt wins over the bare span: it carries the
        // resolved path and a real line:col, not the wire byte offsets.
        XCTAssertEqual(model.location, "src/Counter.flux:12:5")
        XCTAssertEqual(model.snippet?.line, "    Text(count)")
        // Column 5 is 1-based, so the caret sits under its 4th character.
        XCTAssertEqual(model.snippet?.caret, "    ^")
        XCTAssertFalse(model.callSites.isEmpty)
        XCTAssertEqual(model.callSites, ["Counter.onClick @src/Counter.flux:12", "dispatch(handler #7)"])
    }

    func testOverlayFallsBackToTheBareSpanWithoutAnExcerpt() {
        let fault = FluxError(message: "x", kind: .vm, span: SourceSpan(fileID: 3, line: 12, column: 5))

        let model = FluxErrorOverlay(error: fault).model
        XCTAssertEqual(model.location, "file 3:12:5")
        XCTAssertNil(model.snippet)
    }

    func testOverlayShowsNoLocationWithoutASpan() {
        let model = FluxErrorOverlay(error: FluxError(message: "x", kind: .wire)).model
        XCTAssertNil(model.location)
        XCTAssertNil(model.snippet)
    }

    func testOverlayClampsTheCaretToTheSnippet() {
        let beyond = FluxErrorExcerpt(path: "src/Counter.flux", line: 12, column: 40, snippet: "Text(count)")
        let fault = FluxError(message: "x", kind: .vm, excerpt: beyond)

        // Still a visible marker, parked under the line's last character (`)`).
        XCTAssertEqual(FluxErrorOverlay(error: fault).model.snippet?.caret, "          ^")
    }

    func testOverlayOmitsTheCaretForAnUnknownColumn() {
        let unknown = FluxErrorExcerpt(path: "src/Counter.flux", line: 12, column: 0, snippet: "Text(count)")
        let model = FluxErrorOverlay(error: FluxError(message: "x", kind: .vm, excerpt: unknown)).model

        XCTAssertEqual(model.snippet?.line, "Text(count)")
        XCTAssertNil(model.snippet?.caret)
    }

    func testCompileFaultsReplaceTheTreeAndVmFaultsDoNot() {
        XCTAssertEqual(FluxErrorOverlay(error: vmFault()).model.title, "Flux VM fault")
        XCTAssertEqual(FluxErrorOverlay(error: vmFault()).model.kindLabel, "VmError")
        XCTAssertFalse(FluxErrorOverlay(error: vmFault()).model.isFatal)

        let compile = FluxError(message: "expected `Int`, got `String`", kind: .compile)
        XCTAssertTrue(FluxErrorOverlay(error: compile).model.isFatal)
        XCTAssertEqual(FluxErrorOverlay(error: compile).model.title, "Flux compile error")
    }

    func testOverlayMountsInAHostingControllerAndRendersToABitmap() throws {
        let host = UIHostingController(rootView: FluxErrorOverlay(error: vmFault()))
        host.loadViewIfNeeded()
        host.view.frame = CGRect(x: 0, y: 0, width: 390, height: 300)
        host.view.layoutIfNeeded()
        XCTAssertGreaterThan(host.view.bounds.height, 0)

        let renderer = ImageRenderer(content: FluxErrorOverlay(error: vmFault()))
        renderer.proposedSize = ProposedViewSize(width: 390, height: 300)
        let image = try XCTUnwrap(renderer.uiImage)
        XCTAssertGreaterThan(image.size.width, 0)
        XCTAssertGreaterThan(image.size.height, 0)
    }
}
