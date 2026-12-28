//  FluxExecutorAsync.swift
//  The async-future resolver vocabulary for the executor (ADR-0044, MLP v2
//  async), extracted from `FluxExecutor.swift` (FLUX-088 slice 41): the
//  protocol the VM's `AWAIT` suspends through, the synchronous pass-through
//  default, the wall-clock test double, and the capability-keyed resolver the
//  live host injects. The executor state root lives in `FluxExecutor.swift`.

import Foundation

/// Resolves an awaited future handle to its settled value (ADR-0044, MLP v2 async).
///
/// When a handler suspends on `AWAIT`, the VM captures the future handle from the
/// instruction's `future_reg` register and hands it here. The conforming type bridges
/// that handle to the real asynchronous work (a network capability, a timer, a
/// `CapabilityRegistry` async impl) and returns the resolved `FluxValue`. The runtime
/// then resumes the handler with the value in `r0`.
///
/// The default [`PassthroughAsyncResolver`] treats the handle as already-resolved, so
/// synchronous-style `await` (and headless tests) work without a transport. A live
/// host overrides `asyncResolver` with a bridge to its real async capability surface.
public protocol AsyncResolver: Sendable {
    /// Resolves `future` to its settled value, possibly after awaiting real async work.
    ///
    /// `future` is the value the handler's `AWAIT` parked on — the result-cell
    /// signal id (an `.int`) that the `CALL_CAP` returned. A resolver reads that
    /// cell from the graph, performs the real async work (network, timer,
    /// capability), and returns the value the handler should resume with in `r0`.
    func resolve(_ future: FluxValue) async -> FluxValue
}

/// Default resolver: the awaited value is treated as already settled.
///
/// Used headless and in tests where `await` is exercised without a real async
/// backend; the future handle flows straight back as the resolved value. The
/// live host replaces `FluxExecutor.asyncResolver` with a bridge (e.g.
/// `DelayAsyncResolver` or a `CapabilityAsyncResolver`) to real async work.
public struct PassthroughAsyncResolver: AsyncResolver {
    public func resolve(_ future: FluxValue) async -> FluxValue { future }
}

/// Resolves an awaited `Pending` cell after a real wall-clock delay.
///
/// Demonstrates that `AWAIT` genuinely parks the handler until the future
/// settles (rather than running synchronously), using `Task.sleep` on the
/// injected closure so the wait is test-injectable. The resolved value is
/// `Null` — the oracle's `(2,99)` async capability leaves the cell empty, and a
/// `Null` resume is the faithful "no payload" settle. A real capability (LANE-C)
/// supplies a value-bearing resolver via `CapabilityAsyncResolver` instead.
public struct DelayAsyncResolver: AsyncResolver {
    /// Seconds to wait before settling an otherwise-empty `Pending` cell.
    let delay: TimeInterval
    /// The suspend closure; defaults to `Task.sleep` but is injectable so tests
    /// can assert the wait without burning real time.
    let suspend: @Sendable (TimeInterval) async -> Void

    init(delay: TimeInterval = 0.05, suspend: @escaping @Sendable (TimeInterval) async -> Void = { try? await Task.sleep(nanoseconds: UInt64($0 * 1_000_000_000)) }) {
        self.delay = delay
        self.suspend = suspend
    }

    public func resolve(_ future: FluxValue) async -> FluxValue {
        await suspend(delay)
        // The cell id the handler parked on; a real capability-keyed resolver
        // would read it via the graph and return the capability's result. Here
        // the oracle's async stub leaves it empty, so settle to `Null`.
        return .null
    }
}

/// A key -> resolver map for capability-driven async (LANE-C extension point).
///
/// `CALL_CAP` returns a result-cell id; the executor parks on it. This registry
/// lets a live host register a resolver per capability-method key so a camera /
/// network / location call resolves through its real OS bridge. The resolver
/// receives the cell id and a read-only snapshot of the cell's current value.
public struct CapabilityAsyncResolver: AsyncResolver {
    /// A single capability's resolution strategy.
    typealias Resolve = @Sendable (UInt32, FluxValue) async -> FluxValue

    private let resolvers: [UInt32: Resolve]
    /// Used when no keyed resolver matches (or none are registered). The oracle's
    /// `(2,99)` async capability leaves the cell empty, so the default settles to
    /// `Null` after a real (tiny) suspension, mirroring `DelayAsyncResolver`.
    private let `default`: Resolve

    /// Builds a resolver from `(capId << 16 | methodId)` -> resolver closures, with
    /// an optional `default` used when no key matches.
    init(_ entries: [UInt32: Resolve] = [:], default: @escaping Resolve = { _, _ in
        try? await Task.sleep(nanoseconds: 1_000_000)
        return .null
    }) {
        self.resolvers = entries
        self.default = `default`
    }

    /// The composite key used to look a resolver up.
    static func key(capId: UInt32, methodId: UInt32) -> UInt32 {
        (capId << 16) | (methodId & 0xFFFF)
    }

    public func resolve(_ future: FluxValue) async -> FluxValue {
        guard case let .int(cellId) = future else { return .null }
        // LANE-C: the `(capId, methodId)` that owns `cellId` is looked up via the
        // graph's capability table; its keyed resolver runs the real OS bridge
        // (camera/network/location) and returns the settled value. The key is not
        // derivable from the cell id here, so the live host registers resolvers
        // keyed by capability and this entry point dispatches by key. Until that
        // wiring lands, the `default` resolver settles the (empty) reference cell.
        if let resolver = resolvers[UInt32(cellId)] {
            return await resolver(UInt32(cellId), future)
        }
        return await `default`(UInt32(cellId), future)
    }
}
