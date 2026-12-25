//  DeclarativeTierTextAdapterTests.swift
//  FluxUIKitTests — ADR-0048 Phase-1 declarative `Text` prototype (FLUX-065).

import XCTest
@testable import FluxUIKit

final class DeclarativeTierTextAdapterTests: XCTestCase {
    @MainActor func testCreateHostsASwiftUIViewNotALabel() {
        let adapter = DeclarativeTextAdapter()
        let view = adapter.create()
        // The tier switch's observable difference: the imperative tier's view
        // is a `UILabel`; the declarative tier hosts SwiftUI content instead.
        XCTAssertFalse(view is UILabel)
    }

    @MainActor func testUpdateWritesTheObservableModel() {
        let adapter = DeclarativeTextAdapter()
        let view = adapter.create()
        let props = Props([
            Props.propIndex(for: "text"): .str("Hi"),
            Props.propIndex(for: "color"): .record(Props([0: .float(1), 1: .float(0), 2: .float(0)])), // red
            // Font record is positional with size at slot 0, weight name at
            // slot 1 (canonical `FontField` indices).
            Props.propIndex(for: "font"): .record(Props([0: .float(18), 1: .str("bold")])),
            Props.propIndex(for: "maxLines"): .int(3),
        ])
        adapter.update(view, from: Props(), to: props)
        // The whole mutation is a published-property write on the model; the
        // SwiftUI body derives from it. No UILabel is touched anywhere.
        XCTAssertEqual(adapter.model.text, "Hi")
        XCTAssertEqual(adapter.model.font?.size, 18)
        XCTAssertEqual(adapter.model.font?.weight, .bold)
        XCTAssertEqual(adapter.model.color?.red, 1)
        XCTAssertEqual(adapter.model.color?.green, 0)
        XCTAssertEqual(adapter.model.maxLines, 3)
    }

    @MainActor func testUpdateFallsBackToOldPropsWhenNewPropAbsent() {
        let adapter = DeclarativeTextAdapter()
        let view = adapter.create()
        let withText = Props([Props.propIndex(for: "text"): .str("keep")])
        adapter.update(view, from: Props(), to: withText)
        adapter.update(view, from: withText, to: Props())
        XCTAssertEqual(adapter.model.text, "keep")
    }

    @MainActor func testAbsentPropsRenderDefaults() {
        let adapter = DeclarativeTextAdapter()
        let view = adapter.create()
        adapter.update(view, from: Props(), to: Props())
        XCTAssertNil(adapter.model.font, "no font record → the 14pt system default renders")
        XCTAssertNil(adapter.model.color)
        XCTAssertNil(adapter.model.alignment)
        XCTAssertNil(adapter.model.maxLines)
    }

    @MainActor func testDestroyTearsDownTheHostingController() {
        let adapter = DeclarativeTextAdapter()
        let view = adapter.create()
        adapter.destroy(view) // must not throw
        // The adapter is per-node; a fresh create cycle still works.
        _ = adapter.create()
    }
}
