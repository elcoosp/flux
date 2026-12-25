//  DeclarativeRenderPerfHarnessTests.swift
//  FLUX-065 — ADR-0048 Phase-1 measurement, declarative SwiftUI tier leg.
//
//  Mirrors `RenderPerfHarnessTests` with the `declarativeTextTier` registry
//  flag enabled, so the same warm fixture (column root → 24 `Text` leaves,
//  each subscribed to a distinct signal via the ADR-0027 `signalMeta` deps)
//  renders through `DeclarativeTextAdapter` (SwiftUI `Text` hosted in a
//  `UIHostingController`) instead of `UILabel`. This is the measurement
//  object ADR-0048's port-or-ratify decision turns on: one primitive, two
//  tiers, one harness.
//
//  Each sample times the REAL `ShadowTreeReconciler.reconcileDirty` (the
//  published-prop write) plus one forced SwiftUI composition tick
//  (`layoutIfNeeded` on the reconciler's root view) — the declarative tier
//  composes the frame on the layout pass rather than synchronously inside the
//  adapter write, so the timed window must include it to be comparable with
//  the imperative leg's write-→- UILabel-mutation window.
//
//  The record is emitted in the canonical `MetricRecord` schema (kebab-case
//  scenario/kind tags, `latency` sample key — byte-identical to the Android
//  host emitter) as `"scenario":"ios-declarative-dev"`, and pinned by
//  `crates/flux-perf-harness/tests/on_device_record_contract.rs`. The §3.10
//  3 ms budget assertion follows the same physical-device/simulator split as
//  the imperative leg.

import XCTest
import QuartzCore
import UIKit
import FluxUIKit

@testable import FluxHost

/// Builds a shadow node for a stdlib primitive, given its component id + props.
@MainActor
private func mountNode(
    _ id: UInt32,
    componentId: UInt32,
    kind: NodeKind = .primitive,
    props: [Prop] = [],
    children: [Child] = []
) -> ShadowNode {
    ShadowNode(
        id: id,
        kind: kind,
        componentId: componentId,
        props: props,
        childCount: UInt32(children.count),
        children: children,
        handlerCount: 0,
        handlers: [],
        span: FluxSpan(fileId: 0, start: 0, end: 0)
    )
}

final class DeclarativeRenderPerfHarnessTests: XCTestCase {

    /// `tree_size` used in the emitted record (root + leaves).
    private let leafCount = 24
    /// Leaf signal ids start here; leaf `i` subscribes to `leafSignalBase + i`.
    private let leafSignalBase: UInt32 = 0x400

    /// Builds the warm fixture — the imperative leg's tree, but the registry
    /// carries the ADR-0048 feature flag so every `Text` leaf renders through
    /// the declarative SwiftUI adapter.
    @MainActor
    private func buildFixture() -> ShadowTreeReconciler {
        var nodes: [UInt32: ShadowNode] = [:]
        var meta: [UInt32: NodeSignalMeta] = [:]

        let root = mountNode(1, componentId: 2, children: (0 ..< leafCount).map { .node(UInt32(10 + $0)) })
        nodes[1] = root

        for i in 0 ..< leafCount {
            let id = UInt32(10 + i)
            nodes[id] = mountNode(id, componentId: 0, props: [Prop(index: 0, value: .str(7))])
            // Each leaf depends on a distinct signal so a write marks exactly it
            // dirty (R1 — `reconcileDirty` touches only `dependents[S]`).
            meta[id] = NodeSignalMeta(deps: [leafSignalBase + UInt32(i)], thunk: nil, layout: [], itemSlot: nil)
        }

        let frame = FluxFrame(
            version: 1, seq: 0, flags: 0x01,
            root: root,
            nodes: nodes,
            patches: [], handlers: [],
            strings: [StringEntry(stringId: 7, value: "perf")],
            state: [], files: [],
            componentNames: [
                StringEntry(stringId: 0, value: "Text"),
                StringEntry(stringId: 2, value: "Column"),
            ],
            signalMeta: meta
        )

        let table = MaterializationStringTable()
        var reconciler = ShadowTreeReconciler(
            registry: AdapterRegistry(table: table, declarativeTextTier: true),
            table: table
        )
        _ = reconciler.apply(frame)
        return reconciler
    }

    /// Forces one synchronous SwiftUI composition so the timed window includes
    /// the declarative re-render (the imperative tier composes inside the
    /// adapter write; the declarative tier composes on the next layout pass).
    @MainActor
    private func forceTick(_ reconciler: ShadowTreeReconciler) {
        if let root = reconciler.rootView as? UIView {
            root.layoutIfNeeded()
        }
    }

    @MainActor
    func testDeclarativeNodeMutationReconcileIsTimed() throws {
        #if targetEnvironment(simulator)
        // §3.10 budget (3ms) is a *physical-device* target; the simulator adds
        // runloop jitter (see RenderPerfHarnessTests). The record is emitted
        // only where the budget is actually asserted.
        throw XCTSkip("Render-perf budget is physical-device only; simulator p95 is inflated by runloop jitter")
        #else
        var reconciler = buildFixture()

        // Warm up before timing so the first-call cost (controller creation,
        // first SwiftUI body) is excluded from the distribution.
        for i in 0 ..< leafCount {
            let sig = leafSignalBase + UInt32(i)
            _ = reconciler.reconcileDirty(rootId: 1, signalIds: [sig])
            forceTick(reconciler)
        }

        let iterations = 200
        var latencies: [Double] = []
        latencies.reserveCapacity(iterations)
        for _ in 0 ..< iterations {
            // Touch a rotating leaf each iteration so the dirty set stays size 1.
            let sig = leafSignalBase + UInt32((latencies.count) % leafCount)
            let start = CACurrentMediaTime()
            _ = reconciler.reconcileDirty(rootId: 1, signalIds: [sig])
            forceTick(reconciler)
            let elapsed = (CACurrentMediaTime() - start) * 1000.0
            latencies.append(elapsed)
        }

        latencies.sort()
        let p95 = latencies[min(latencies.count - 1, Int(Double(latencies.count) * 0.95))]
        XCTAssertLessThan(
            p95, 3.0,
            "declarative-tier node-mutation p95 \(p95)ms must stay under §3.10 3ms ceiling"
        )

        // Emit a MetricRecord-shaped JSON for the Rust `ci_ondevice` gate —
        // the canonical kebab-case schema (`MetricSample.latency` key), the
        // schema arm the §3.10 gate evaluates for the declarative tier.
        let samples = latencies.map { String(format: "{\"latency\":%.4f,\"size\":1}", $0) }.joined(separator: ",")
        let json = """
        {"scenario":"ios-declarative-dev","kind":"node-mutation","tree_size":\(leafCount + 1),"samples":[\(samples)]}
        """
        print("RENDER_PERF \(json)")
        #endif
    }
}
