//  WebHostCapabilities.swift
//  FLUX-048 — the WebView escape hatch's async half (cap 12), mirroring
//  `HttpCapabilities+Entries.swift`.
//
//  `load` (12,1) and `sendMessage` (12,3) are request-style: the injected
//  `NativeCapabilityHost` issues the real WebKit call synchronously and the
//  cell settles immediately (mirroring `DeepLink.open`).
//
//  `evaluate` (12,2) is genuinely **asynchronous** — the JS result only exists
//  after WebKit runs the script, and the capability impl runs without a string
//  table. Its impl allocates a `Pending` result cell, stashes the request in a
//  shared `WebHostRequestStore`, and returns the cell id immediately. The
//  executor's `WebHostAsyncResolver` — which reads the *current* live string
//  table and the `WebHostBridge` — later performs the real JS run and settles
//  the cell (ADR-0045). This mirrors the `Http` path exactly: the registry and
//  the resolver must be constructed from the same store.

import Foundation
import FluxUIKit

/// A pending `WebView.evaluate` request, stashed by the `CALL_CAP` (12,2) impl
/// and consumed by the executor's async resolver (ADR-0045).
struct WebHostRequest {
    /// The interned id of the script to run in the page.
    let scriptId: UInt32
}

/// The shared store of in-flight `WebView.evaluate` requests, keyed by the
/// result-cell id the `CALL_CAP` returned. A reference type so the capability
/// impl (which writes) and the executor's async resolver (which reads + performs
/// the JS run) share one instance.
///
/// Values are safe to share across the single reactive dispatcher the VM runs on
/// (ADR-0027); no internal concurrency is introduced here.
final class WebHostRequestStore: @unchecked Sendable {
    private var pending: [UInt32: WebHostRequest] = [:]

    /// Records a pending request for `cellId`.
    func put(
        _ cellId: UInt32,
        _ request: WebHostRequest
    ) {
        pending[cellId] = request
    }

    /// Returns the pending request for `cellId`, or `nil` if none.
    func get(_ cellId: UInt32) -> WebHostRequest? { pending[cellId] }

    /// Removes the pending request for `cellId`.
    func remove(_ cellId: UInt32) { pending[cellId] = nil }
}

/// The `WebView` (cap 12) registry entries + async resolver (FLUX-048).
/// `internal` (not `private`) because `FluxExecutor` constructs them from
/// another file in the same `FluxHost` module.
enum WebHostCapabilities {
    /// Canonical `prop_index_for_name` (Appendix C) — FNV-1a-32 masked to u16,
    /// the same derivation as `flux_ir::lower::prop_index_for_name`.
    private static func propIndex(for name: String) -> UInt16 {
        var hash: UInt32 = 0x811c_9dc5
        for b in name.utf8 {
            hash ^= UInt32(b)
            hash &*= 0x0100_0193
        }
        return UInt16(truncatingIfNeeded: hash)
    }

    /// The three `WebView` entries: `load` (12,1) / `sendMessage` (12,3)
    /// delegate to the injected `NativeCapabilityHost` (the app shell issues the
    /// real WebKit calls synchronously; the dev echo otherwise), and `evaluate`
    /// (12,2) stashes the script id for the async resolver.
    ///
    /// `CALL_CAP` arguments are packed positionally (field 0 = first argument —
    /// see `emit_call_cap` in `flux-ir`), so the arg extraction reads `fields[0]`.
    static func entries(
        store: WebHostRequestStore,
        nativeHost: any NativeCapabilityHost
    ) -> [(UInt32, UInt16, CapabilityImpl)] {
        [
            (12, 1, { capId, methodId, arg, signals in
                try nativeHost.call(capId, methodId, arg, &signals)
            }),
            (12, 3, { capId, methodId, arg, signals in
                try nativeHost.call(capId, methodId, arg, &signals)
            }),
            (12, 2, { _, _, arg, signals in
                guard case let .record(fields) = arg, !fields.isEmpty else {
                    throw VmError.typeMismatch(offset: 0)
                }
                guard case let .str(scriptId) = fields[0].value else {
                    throw VmError.typeMismatch(offset: 0)
                }
                let id = signals.allocateCell()
                signals.markPending(id)
                store.put(id, WebHostRequest(scriptId: scriptId))
                return id
            }),
        ]
    }

    /// Builds the `WebView` async resolver; `next` settles every non-WebView
    /// future (the `Http` resolver in the live host).
    static func makeResolver(
        store: WebHostRequestStore,
        tableProvider: @Sendable @escaping () -> MaterializationStringTable,
        next: any AsyncResolver
    ) -> any AsyncResolver {
        WebHostAsyncResolver(store: store, tableProvider: tableProvider, next: next)
    }
}

/// The `WebView` async resolver (FLUX-048): settles a parked `evaluate` cell by
/// running the script in the live page (through the `WebHostBridge`) and
/// interning the JS result. Non-`WebView` futures pass through to `next`.
internal struct WebHostAsyncResolver: AsyncResolver {
    let store: WebHostRequestStore
    let tableProvider: @Sendable () -> MaterializationStringTable
    let next: any AsyncResolver

    func resolve(_ future: FluxValue) async -> FluxValue {
        guard case let .int(cellId) = future else { return next.resolve(future) }
        guard let request = store.get(UInt32(cellId)) else { return next.resolve(future) }
        store.remove(UInt32(cellId))
        let table = tableProvider()
        let script = table.lookup(request.scriptId) ?? ""
        // The bridge hops to the main actor internally; the reactive core is
        // main-actor-confined (ADR-0027), so the settle below is main-thread.
        let result = await WebHostBridge.shared.evaluateAwaiting(script)
        guard let result else { return .null }
        // The JS result must reach the VM as a resolvable .str; intern it.
        return .str(table.intern(result))
    }
}
