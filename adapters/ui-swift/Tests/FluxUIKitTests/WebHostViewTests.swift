//  WebHostViewTests.swift
//  FluxUIKitTests — `WebHost` adapter (FLUX-048).

import XCTest
import WebKit
@testable import FluxUIKit

final class WebHostViewTests: XCTestCase {
    @MainActor func testCreateProducesWebView() {
        let adapter = WebHostView()
        let view = adapter.create()
        XCTAssertNotNil(view as WKWebView)
    }

    @MainActor func testUpdateWithHttpSrcLoadsWithoutThrowing() {
        let adapter = WebHostView()
        let view = adapter.create()
        // A valid http(s) src must navigate without throwing; the actual
        // network load is async and irrelevant to the adapter contract.
        adapter.update(view, from: Props(), to: Props([Props.propIndex(for: "src"): .str("https://example.com")]))
        adapter.destroy(view) // must not throw
    }

    @MainActor func testUpdateWithEmptySrcIsNoOp() {
        let adapter = WebHostView()
        let view = adapter.create()
        // An empty/missing src is a no-op (graceful degrade), not a crash.
        adapter.update(view, from: Props(), to: Props())
        adapter.destroy(view) // must not throw
    }
}

// ── FLUX-048 message bridge ──────────────────────────────────────────────────

@MainActor func testBindHandlerRegistersLiveWebviewWithBridge() {
    let bridge = WebHostBridge()
    let adapter = WebHostView(bridge: bridge)
    let view = adapter.create()
    adapter.bindHandler(5, to: view, nodeId: 42)

    let registered = bridge.primaryWebView()
    XCTAssertTrue(registered === view, "bindHandler must register the live webview under its node id")
    adapter.destroy(view)
    XCTAssertNil(bridge.primaryWebView(), "destroy must unregister the webview")
}

@MainActor func testWebMessageDispatchesBoundOnMessageHandlerWithPayload() {
    let adapter = WebHostView()
    let executor = MockExecutor()
    adapter.executor = executor
    let view = adapter.create()
    adapter.bindHandler(7, to: view, nodeId: 9)

    adapter.handleWebMessage(body: "hello from page")

    XCTAssertEqual(executor.dispatched.count, 1, "exactly one event for one web message")
    XCTAssertEqual(executor.dispatched[0].handlerId, 7, "the bound onMessage handler id")
    XCTAssertEqual(executor.dispatched[0].nodeId, 9, "the node identity stamps the event scope")
    XCTAssertEqual(executor.dispatched[0].payload, .str("hello from page"), "the message is the payload")
    adapter.destroy(view)
}

@MainActor func testWebMessageWithoutBoundHandlerIsDroppedWithoutCrash() {
    let adapter = WebHostView()
    let executor = MockExecutor()
    adapter.executor = executor
    let view = adapter.create()
    // No bindHandler call — no onMessage handler is bound.

    adapter.handleWebMessage(body: "unsolicited")

    XCTAssertFalse(executor.didDispatch, "a message with no bound handler must not dispatch")
    adapter.destroy(view)
}

@MainActor func testBridgeEvaluateWithoutMountedWebviewCompletesNil() {
    let bridge = WebHostBridge()
    let expectationDone = XCTestExpectation(description: "evaluate completes")
    bridge.evaluate("1 + 1") { result in
        XCTAssertNil(result, "no mounted web content → nil result, never a crash")
        expectationDone.fulfill()
    }
    wait(for: [expectationDone], timeout: 2)
}

@MainActor func testBridgePostWithoutMountedWebviewIsSilentNoOp() {
    // No mounted web content: post must be a silent no-op (never a crash).
    WebHostBridge().post("hello")
}

@MainActor func testBridgeJsonStringLiteralEscapesHostilePayloads() {
    let literal = WebHostBridge.jsonStringLiteral("a\"b\nc")
    XCTAssertEqual(literal, "\"a\\\"b\\nc\"", "the payload is a safe quoted JSON literal")
}
