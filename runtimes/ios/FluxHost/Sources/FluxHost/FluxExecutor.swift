//  FluxExecutor.swift
//  Dispatches an incoming frame through the VM and signal graph (FLUX-006 scope
//  items 7 & 9) and drives the real `FluxUIKit` adapters (FLUX-016), on the
//  main actor.
//
//  The executor is the boundary between the (future) WebSocket transport and the
//  native UI. In dev mode it is driven synchronously from tests; in the live app
//  the transport hands raw frames to `apply(_:)` and `dispatch(_:)` on the main
//  actor, the VM evaluates handler closures via `FluxBytecodeVM.run`, then the
//  resulting signal writes are reconciled back into the live UIKit tree. No VM
//  error is ever allowed to escape: a fault is captured into `lastError` and
//  surfaced as an error overlay by `FluxRootView`.
//
//  Split into single-responsibility modules (FLUX-088 slice 41): this file is
//  the state root — the class declaration, every stored property, `init`, the
//  computed error/root-view surface and `seedSignal`. The per-responsibility
//  behavior lives in extension modules `FluxExecutor{Async,Frames,Dispatch,
//  Events,Support}.swift`. The stored state is module-internal (was `private`)
//  so those extension files can drive it; the public API surface is unchanged.

import Foundation
import UIKit
import OSLog
import FluxUIKit

/// The outcome of dispatching one frame.
struct DispatchResult: Sendable {
    /// Node ids whose views were (re)built or updated by the reconciler.
    let builtOrUpdated: [UInt32]
    /// The signals written by handler evaluation, sorted by id.
    let signals: [(UInt32, FluxValue)]
    /// `nil` on success, or the VM error that occurred.
    let error: VmError?
}

@MainActor
public final class FluxExecutor: FluxUIKit.FluxExecutor {
    /// The live signal graph.
    var graph: SignalGraph
    /// Seeds a signal in the live graph (used by the reconciler to bind a
    /// `ForEach` row's `item` slot to each list element during expansion).
    internal func seedSignal(_ id: UInt32, _ value: FluxValue) {
        graph.write(id, value)
    }
    /// The reconciler driving the real UIKit views.
    var reconciler: ShadowTreeReconciler
    /// The interned string table from the most recent Init frame.
    var table = MaterializationStringTable()
    /// The async-future resolver for `await` (ADR-0044). Defaults to the synchronous
    /// pass-through; a live host replaces it with a bridge to its real async
    /// capability surface (network/timer/etc.).
    public var asyncResolver: any AsyncResolver = PassthroughAsyncResolver()
    /// The OS-permission gate for `CALL_CAP` (FLUX-049). Defaults to
    /// `AllowAllPermissionChecker`; the production host injects a real OS-backed
    /// checker (`AuthorizationStatus`) so a denied grant surfaces as a red banner
    /// rather than a crash.
    public var permissionChecker: PermissionChecker = AllowAllPermissionChecker()
    /// The shared pending-`Http`-request store (FLUX-047); consulted by the
    /// default async resolver so a fetched cell resolves through the network.
    private let httpRequests = HttpRequestStore()
    /// FLUX-048: the in-flight `WebView.evaluate` requests the async resolver settles.
    private let webRequests = WebHostRequestStore()
    /// The production `Http` transport (FLUX-047); `URLSessionHttpTransport`.
    private let httpTransport: HttpTransport = URLSessionHttpTransport()
    /// The capability registry (audit C10: shares store with async resolver).
    var capRegistry = CapabilityRegistry()
    /// Handler id → (closure descriptor + bytecode blob + pre-decoded instruction
    /// stream). The decoded `[Instruction]` is produced once at registration (R3)
    /// and reused on every dispatch, so the per-tap hot path never re-decodes. A
    /// re-registration replaces the entry and invalidates the cache.
    var handlerClosures: [UInt32: (closure: ClosureRef, bytecode: [UInt8], decoded: [Instruction]?)]
    /// The most recent full frame's node table, kept so handler dispatches can
    /// re-reconcile the affected views after a signal write.
    var currentNodes: [UInt32: ShadowNode]
    /// The most recent full root id.
    var currentRootId: UInt32?
    /// Audit H9: serializes dispatches so two interleaved taps don't lose
    /// signal writes. Each dispatch works on `var store = graph` and commits
    /// at HALT; concurrent dispatches would race on `graph`.
    var isDispatching = false
    var pendingEvents: [FluxEvent] = []
    /// Monotonic counter for FLUX_FRAME_DUMP filenames.
    var frameSequenceNumber: Int = 0
    /// The most recent VM error, surfaced to the UI overlay.
    public internal(set) var lastError: VmError?
    /// The most recent server-side compile/type error, delivered via an `Error`
    /// (0x03) frame. `nil` until a recompile fails. Surfaced as a banner overlay
    /// while the last successfully-rendered tree stays on screen (Appendix E §E.6).
    public internal(set) var serverError: ServerError?
    /// Resolved source-map paths (file id → path), refreshed each frame.
    var sourcePaths: [UInt32: String] = [:]
    /// The handler currently being dispatched, for mapping a VM fault to its
    /// closure's source excerpt.
    var currentHandlerId: UInt32?
    /// The unified error surfaced to the overlay (ADR-0057): collapses `lastError`
    /// (VM fault) and `serverError` (compile error) into one `FluxError` with an
    /// ADR-0057 source excerpt when available. `nil` when no fault is active.
    public var lastFluxError: FluxError? {
        if let server = serverError {
            var span: SourceSpan?
            if let s = server.span { span = SourceSpan(fileID: s.fileId, line: s.start, column: s.end) }
            var excerpt: FluxErrorExcerpt?
            if let ex = server.excerpt {
                let path = sourcePaths[ex.fileId] ?? "file \(ex.fileId)"
                excerpt = FluxErrorExcerpt(path: path, line: ex.line, column: ex.column, snippet: ex.snippet)
            }
            return FluxError(message: server.message, kind: .compile, span: span, excerpt: excerpt)
        }
        if let vm = lastError {
            var span: SourceSpan?
            var excerpt: FluxErrorExcerpt?
            if let closure = currentHandlerId.flatMap({ handlerClosures[$0]?.closure }) {
                span = SourceSpan(fileID: closure.span.fileId, line: closure.span.start, column: closure.span.end)
                if let ex = closure.excerpt {
                    let path = sourcePaths[ex.fileId] ?? "file \(ex.fileId)"
                    excerpt = FluxErrorExcerpt(path: path, line: ex.line, column: ex.column, snippet: ex.snippet)
                }
            }
            return FluxError(
                message: "\(vm.kind.name) at byte offset \(vm.offset)",
                kind: .vm,
                span: span,
                excerpt: excerpt
            )
        }
        return nil
    }
    /// The report from the most recent `dispatch`'s dirty-set reconcile (R1), for
    /// test assertions; empty when the dispatch touched no signal-dependent node.
    var lastReconcile: ReconcileReport = ReconcileReport()
    /// The root native view of the currently applied tree, or `nil` before any
    /// `Init` frame has built one. The host mounts this on screen.
    ///
    /// Delegates to the reconciler's own root tracking so a Delta that replaces
    /// the root (node ids unstable across edits) still presents the live root
    /// view rather than a stale, destroyed id.
    public var rootView: UIView? {
        reconciler.rootView as? UIView
    }
    /// Invoked on the main actor after a successful frame application or a
    /// dirty-set reconcile, so the host can mount/update the on-screen view
    /// without polling. Set by the mount controller; `nil` when no host is
    /// attached (e.g. headless tests).
    public var onTreeChanged: (@MainActor () -> Void)?
    /// Audit H10: the error overlay cannot observe a plain property. Fires
    /// whenever a new error is recorded so SwiftUI can re-render.
    public var onError: ((FluxError) -> Void)?

    /// Creates an executor backed by `graph` and an `AdapterRegistry` built from
    /// `table`.
    /// - Parameters:
    ///   - graph: the live signal graph.
    ///   - registry: the adapter registry resolving primitives to views.
    ///   - userModuleEntries: the FLUX-046 user-capability entries this build
    ///     registers (the native-module escape hatch); appended after the dev
    ///     table so their derived user-band `(capId, methodId)` keys resolve on
    ///     this host, last-wins like every other registry entry.
    public init(
        graph: SignalGraph,
        registry: AdapterRegistry,
        userModuleEntries: [(UInt32, UInt16, CapabilityImpl)] = []
    ) {
        self.graph = graph
        self.table = MaterializationStringTable()
        self.reconciler = ShadowTreeReconciler(registry: registry, executor: nil, table: table)
        self.handlerClosures = [:]
        self.currentNodes = [:]
        self.currentRootId = nil
        self.lastError = nil
        self.reconciler.setExecutor(self)
        // FLUX-047: the default async resolver settles parked `Http` cells (cap 14)
        // through the real network using the live string table; non-Http futures
        // fall through to the pass-through (the cell id itself is settled).
        // The resolver is always invoked on the main actor (inside
        // `runHandlerAsync`), so reading the per-frame `table` via
        // `MainActor.assumeIsolated` is safe and yields the *current* table
        // (capturing it by value at init would hand the resolver a stale, empty
        // table and silently break URL/body id resolution on the live app).
        self.asyncResolver = WebHostCapabilities.makeResolver(
            store: webRequests,
            tableProvider: { [weak self] in
                MainActor.assumeIsolated { self?.table ?? MaterializationStringTable() }
            },
            next: HttpAsyncResolver(
                store: httpRequests,
                transport: httpTransport,
                tableProvider: { [weak self] in
                    MainActor.assumeIsolated { self?.table ?? MaterializationStringTable() }
                }
            )
        )
        // Audit C10: the registry's Http/Persist entries MUST share the same
        // HttpRequestStore the async resolver polls, otherwise a request
        // written by the capability is never observed by the resolver.
        // Replace the httpPersistEntries with ones sharing our store.
        var devEntries = CapabilityRegistry.makeDev(
            backend: InMemoryStorageBackend(),
            nativeHost: CapabilityRegistry.realNativeHost ?? DevNativeCapabilityHost()
        ).table
        // Remove any existing http/persist entries (caps 14/15) and add shared ones
        devEntries.removeAll { $0.capId == 14 || $0.capId == 15 }
        devEntries.append(contentsOf: CapabilityRegistry.httpPersistEntries(
            store: httpRequests,
            transport: httpTransport
        ))
        // FLUX-048: same store-sharing contract for the WebView bridge — the
        // (12,2) evaluate entry stashes into `webRequests`, which the resolver
        // above polls; `load`/`sendMessage` delegate to the real native host
        // (synchronous request-style WebKit calls).
        devEntries.removeAll { $0.capId == 12 }
        devEntries.append(contentsOf: WebHostCapabilities.entries(
            store: webRequests,
            nativeHost: CapabilityRegistry.realNativeHost ?? DevNativeCapabilityHost()
        ))
        // FLUX-046: register the user modules' entries (last-wins) so a
        // user-declared capability dispatches to its host wrapper.
        devEntries.append(contentsOf: userModuleEntries)
        self.capRegistry = CapabilityRegistry(entries: devEntries, store: InMemoryStorageBackend())
        // When DevTools connects, replay the current shadow tree so its component
        // tree populates immediately (FLUX-039: snapshot-on-connect).
        fluxDevtoolsOnConnect = { [weak self] in
            self?.reconciler.emitSnapshot()
        }
    }
}
