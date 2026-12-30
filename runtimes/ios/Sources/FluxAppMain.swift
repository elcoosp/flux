//  FluxAppMain.swift
//  The Flux dev-mode host application (FLUX-006) + FR-017 reconnect UX.
//
//  In dev mode this app is precompiled once and thereafter receives binary
//  patches over WebSocket; it is never rebuilt to see a UI change. In release
//  mode the same IR is code-generated to SwiftUI ahead of time. `FluxRootView`
//  hosts the reconciled native tree, layers the VM error overlay (Appendix E
//  §E.6), and — per FR-017 — shows a "Reconnecting…" banner with a 1-second
//  retry while the dev-server socket is down.

import SwiftUI
import FluxHost
import UserNotifications

/// The Flux dev-mode host application.
@main
struct FluxAppMain: App {
    var body: some Scene {
        WindowGroup {
            FluxRootView()
        }
    }
}

/// Host view for the reconciled native tree plus the error and reconnect
/// overlays.
///
/// The reconciler driving `FluxExecutor` builds real `UIView`s (FLUX-016) into a
/// tree keyed by stable node id. This view mounts that tree inside a
/// `FluxHostController` via `UIViewControllerRepresentable`, feeds frames from
/// the live `FluxWebSocketTransport` into the runtime, and layers two overlays
/// on top: a VM fault banner (Appendix E §E.6, never crashes) and the FR-017
/// "Reconnecting…" banner while the socket is down.
struct FluxRootView: View {
    /// The executor owning the graph, reconciler and last error.
    @State private var executor: FluxExecutor
    /// The connection state driving the reconnect banner (FR-017).
    @StateObject private var connection: HostConnectionState
    /// The live WebSocket transport feeding frames into the executor.
    @State private var transport: FluxTransport
    /// Audit H10: publishes the latest executor fault so SwiftUI re-renders
    /// the error overlay. `FluxExecutor.lastFluxError` alone does not trigger
    /// a view update because `FluxExecutor` is not `ObservableObject`.
    @StateObject private var errorModel = ErrorModel()

    /// Bridges executor faults into an `ObservableObject` for SwiftUI.
    @MainActor
    final class ErrorModel: ObservableObject {
        @Published var fluxError: FluxError?
    }

    init() {
        // FLUX-035: register the release-only crash reporter before any runtime
        // work starts, so a launch-path crash still lands in `lastCrash`. The
        // Debug gate compiles this out — dev telemetry (ADR-0040) and release
        // crash reporting never mix. The Release-configuration compile gate in
        // ios-check.yml machine-verifies this block.
        #if !DEBUG
        CrashReporter.shared.install()
        #endif
        // Seed the standard-library component names so the registry can resolve
        // each primitive's adapter once an Init frame interns them. The dev
        // host starts with an empty graph until the first Init frame arrives.
        let table = MaterializationStringTable()
        table.store(id: 0, value: "Text")
        table.store(id: 1, value: "Button")
        table.store(id: 2, value: "Column")
        table.store(id: 3, value: "Row")
        table.store(id: 4, value: "TextField")
        table.store(id: 5, value: "Router")
        table.store(id: 6, value: "Screen")
        let registry = AdapterRegistry(table: table)
        // FLUX-045: inject the real device-OS capability host so the six concrete
        // caps (6..=11) perform genuine Apple-framework work (UNUserNotificationCenter /
        // LAContext / BGTaskScheduler / FileManager / UIApplication / CMMotionManager)
        // instead of the dev-safe echoes. The Foundation-only `FluxHost` core stays
        // pure; the real bodies live in the app target's `IOSNativeCapabilityHost`.
        CapabilityRegistry.realNativeHost = IOSNativeCapabilityHost(table: table)
        // FLUX-046: register the reference user-capability wrapper over the
        // real file SDK (the app's Documents directory). Its derived
        // user-band ids resolve here, and its (name, id, methods) triple is
        // advertised in the Hello handshake below so the server's
        // `is_satisfied` check accepts a user-declared
        // `capability Notes { ... }` from the project.
        let notes = NotesModule(
            directory: FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
        )
        let runtime = FluxExecutor(
            graph: SignalGraph(),
            registry: registry,
            userModuleEntries: notes.registryEntries()
        )
        let connection = HostConnectionState()
        // Dev server endpoint. Resolution order:
        //   1. `FLUX_WS_URL` launch environment variable (lets a simulator or
        //      physical device reach the Mac's LAN IP without rebuilding the app),
        //   2. the `FLUX_WS_URL` Info.plist key (CI / pre-provisioned builds),
        //   3. loopback default.
        // A simulator or device that cannot reach the Mac's loopback should be
        // launched with `FLUX_WS_URL=ws://<mac-lan-ip>:7331` (see AGENTS.md §3.9).
        let wsUrlString = ProcessInfo.processInfo.environment["FLUX_WS_URL"]
            ?? (Bundle.main.object(forInfoDictionaryKey: "FLUX_WS_URL") as? String)
            ?? "ws://127.0.0.1:7331"
        let model = ErrorModel()
        // Audit P2.34: never fatal on bad URL; fall back to loopback default.
        let wsUrl: URL
        if let parsed = URL(string: wsUrlString) {
            wsUrl = parsed
        } else {
            model.fluxError = FluxError(
                message: "Invalid FLUX_WS_URL: \(wsUrlString) — falling back to loopback",
                kind: .invalidFrame,
                span: nil
            )
            wsUrl = URL(string: "ws://127.0.0.1:7331")!
        }
        let transport = FluxWebSocketTransport(
            url: wsUrl,
            userModules: [notes.advertised()]
        )
        _executor = State(initialValue: runtime)
        _connection = StateObject(wrappedValue: connection)
        _transport = State(initialValue: transport)
        _errorModel = StateObject(wrappedValue: model)
        // Audit H10: wire executor faults into the error model so the overlay
        // re-renders when a fault occurs.
        runtime.onError = { [weak model] err in
            DispatchQueue.main.async { model?.fluxError = err }
        }
    }

    var body: some View {
        ZStack {
            FluxHostRepresentable(executor: executor)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .accessibilityLabel("Flux root")
            if let error = errorModel.fluxError {
                FluxErrorOverlay(error: error)
            }
            if connection.isReconnecting {
                ReconnectingOverlay()
            }
        }
        .task {
            let _ = try? "TASK_RAN \(Date())\n".write(to: URL(fileURLWithPath: NSTemporaryDirectory() + "flux_task.log"), atomically: true, encoding: .utf8)
            // Open the socket and bind status → banner. Frames decode on the
            // main actor (FluxExecutor is @MainActor) and drive the tree; the dev
            // server pushes a fresh Init frame on each (re)connect, so a
            // reconnect implicitly re-requests the tree (FR-017).
            connection.bind(transport)
            transport.onFrame = { [executor] data in
                executor.handleFrame(data)
            }
            transport.connect()
            // Open the host → DevTools channel so the Flux DevTools desktop app
            // can observe the live VM/signal flow (PRD-P). Telemetry rides the
            // existing `:7331` patch-channel WebSocket (the only port the iOS
            // Simulator forwards from the device), so no separate device→:7333
            // socket is needed. `transport.send` drops frames when offline.
            fluxDevtoolsConnect(send: { transport.send($0) })
        }
        .onDisappear {
            transport.close()
        }
    }
}

/// Bridges `FluxHostController` into SwiftUI, hosting the reconciler's root
/// `UIView`. The controller is created once and retained; the reconciler still
/// owns every per-node view (the controller only mounts the root).
private struct FluxHostRepresentable: UIViewControllerRepresentable {
    let executor: FluxExecutor

    func makeUIViewController(context: Context) -> FluxHostController {
        FluxHostController(executor: executor)
    }

    func updateUIViewController(_ controller: FluxHostController, context: Context) {
        // The reconciler drives in-place view updates; nothing to sync here.
    }
}
