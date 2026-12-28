//  TelemetryBridge.swift
//  The batching DevTools channel (Appendix D §D.12, spec §3.3), extracted
//  from `Telemetry.swift` (FLUX-088 slice 44): the thread-safe bridge that
//  batches telemetry off the VM/UI threads and the `fluxDevtools*` globals
//  that connect it to the host transport. The event model lives in
//  `Telemetry.swift`, the primitive encoders in `TelemetryEncode.swift`.

import Foundation

/// Thread-safe batching queue that flushes telemetry to the WebSocket.
///
/// The VM and signal graph call `emit` from their evaluation context; the
/// bridge serializes onto its own queue and batches (every 16 ms or on a
/// 10-event threshold) so instrumentation never blocks the VM or UI thread
/// (spec §3.3).
// @unchecked Sendable: every piece of mutable state (`pending`,
// `flushTimer`) is confined to the serial `queue` — all access happens
// inside queue.async/queue.sync blocks — so concurrent `emit` calls from
// any thread are race-free without locks.
public final class TelemetryBridge: VMTelemetrySink, @unchecked Sendable {
    /// Flush once this many events accumulate in the batch.
    private static let batchSize = 10
    /// Maximum time an event waits in the batch before a flush is forced.
    private static let batchInterval: TimeInterval = 0.016
    private let queue = DispatchQueue(label: "dev.flux.telemetry")
    private var pending: [TelemetryEvent] = []
    /// A pending 16 ms flush timer; cancelled when a threshold flush fires first.
    private var flushTimer: DispatchWorkItem?

    /// Appends an event to the batch and flushes (a) once `batchSize` events
    /// accumulate or (b) after `batchInterval` elapses, whichever comes first.
    /// Batching keeps instrumentation off the VM/UI hot path even when `vmStep`
    /// emits one event per instruction (spec §3.3). A single `signalWrite` (e.g.
    /// one counter tap) still drains within 16 ms, so the live path stays
    /// observable. (Restores the batching that the per-event `flush()` DIAGNOSIS
    /// temporarily disabled.)
    public func emit(_ event: TelemetryEvent) {
        queue.async {
            self.pending.append(event)
            if self.pending.count >= TelemetryBridge.batchSize {
                self.flushTimer?.cancel()
                self.flushTimer = nil
                self.flush()
                return
            }
            if self.flushTimer == nil {
                let item = DispatchWorkItem { [weak self] in
                    self?.flushTimer = nil
                    self?.flush()
                }
                self.flushTimer = item
                self.queue.asyncAfter(deadline: .now() + TelemetryBridge.batchInterval, execute: item)
            }
        }
    }

    /// Encodes and forwards all pending events (called on the bridge queue).
    func flush() {
        guard !pending.isEmpty else { return }
        let batch = pending
        pending.removeAll()
        var frame = Data()
        frame.append(contentsOf: FluxTelemetryMagic.bytesLE())
        frame.append(0x02)
        frame.append(0x10)
        frame.append(contentsOf: UInt16(batch.count).bytesLE())
        for event in batch {
            event.encode(into: &frame)
        }
        // The concrete send is performed by the host transport, which retains
        // this bridge and observes `pending` via `takePending()`.
        onFlush?(frame)
    }

    /// Hook the host transport sets to actually transmit a batched frame.
    var onFlush: ((Data) -> Void)?

    /// Drains and returns all pending events (test/transport helper).
    func takePending() -> [TelemetryEvent] {
        queue.sync {
            let batch = pending
            pending.removeAll()
            return batch
        }
    }
}

/// The active DevTools telemetry sink, or `nil` when DevTools is disconnected.
///
/// The VM and signal graph call `fluxDevtoolsEmit` after each observable step;
/// when no sink is attached the call is a no-op (zero release impact).
///
/// Marked `nonisolated(unsafe)` because it is externally synchronized: it is
/// assigned exactly once at host startup (before any handler runs) and only
/// ever read afterwards, so the Swift 6 concurrency checker's global-mutable
/// state rule does not apply.
nonisolated(unsafe) public var fluxDevtoolsSink: (any VMTelemetrySink)?

/// Opens the host → DevTools channel and installs the telemetry sink so
/// emitted VM/signal events flow to the dev server. Telemetry is sent over the
/// existing host patch-channel WebSocket (`send`, supplied by the app — it is
/// the same `FluxTransport.send` the host already uses for dispatch events).
/// Routing to connected DevTools apps happens server-side (the dev server fans
/// `Telemetry` `0x10` frames received on `:7331` out to every DevTools
/// subscriber). This avoids a separate device→:7333 socket, which the iOS
/// Simulator cannot reach (it only forwards the `:7331` loopback port).
///
/// Safe to call when no dev server is running: `send` simply drops frames.
public func fluxDevtoolsConnect(send: @escaping (Data) -> Void) {
    let bridge = TelemetryBridge()
    fluxDevtoolsSetSink(bridge)
    bridge.onFlush = { frame in
        send(frame)
    }
    // Replay the host's current shadow tree so a freshly-connected DevTools
    // shows the component hierarchy immediately, without waiting for the next
    // mount/tap. The reconciler registers this hook at startup.
    fluxDevtoolsOnConnect?()
}

/// Hook the host sets to replay its current shadow tree when DevTools connects.
///
/// Called exactly once, right after the telemetry sink is attached, so the
/// DevTools component tree populates from the already-built node graph instead
/// of requiring a fresh reconcile (which only happens on mount or interaction).
nonisolated(unsafe) public var fluxDevtoolsOnConnect: (() -> Void)?

/// Attaches (or clears) the DevTools telemetry sink.
public func fluxDevtoolsSetSink(_ sink: (any VMTelemetrySink)?) {
    fluxDevtoolsSink = sink
}

/// Emits a telemetry event if a DevTools sink is attached.
/// Audit H11: no-op stub in Release so the call sites compile but the
/// per-instruction + signal telemetry is compiled out.
public func fluxDevtoolsEmit(_ event: TelemetryEvent) {
    #if DEBUG
    fluxDevtoolsSink?.emit(event)
    #endif
}
