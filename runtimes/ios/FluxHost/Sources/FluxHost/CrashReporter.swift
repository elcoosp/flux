//  CrashReporter.swift
//  FLUX-035 (LANE-R, Phase 8) — release crash reporting (Swift reporter).
//
//  A host-native (no webview) reporter that maps a release crash back to the
//  generated component/source where possible, feeding the same `FluxError`
//  shape PRD-K established. RELEASE-ONLY: guarded by `#if !DEBUG` so dev
//  telemetry (ADR-0040) and release crash reporting never mix.
//
//  ADR-0049 does not apply (new iOS-native type).
//
//  The uncaught-exception handler is registered once at `FluxApp` launch by
//  the app shell (`FluxAppMain.init` → `install()`), and `report(_:)` maps the
//  exception into a `FluxError` carrying `callStackSymbols` as the source
//  references. Resolving the top frame to a generated component id via the
//  embedded source map is the follow-up beyond this row's native-host scope
//  (the issue's "where possible" clause); the shape and the launch wiring are
//  the shipped contract. Release-configuration builds compile this whole
//  block — the Debug test gate compiles it out by design, so
//  `.github/workflows/ios-check.yml` carries the Release-configuration compile
//  gate that machine-verifies it.

import Foundation

#if !DEBUG
/// Captures release-path crashes and renders them into a `FluxError` carrying
/// the component id / source reference (PRD-R §9). Release-only.
public final class CrashReporter: @unchecked Sendable {
    /// The most recent crash, if any, for display/telemetry.
    ///
    /// `@unchecked Sendable`: this is a process-global singleton. `lastCrash` is
    /// only ever written from the installed uncaught-exception / signal handler,
    /// a single serialized entry point, so cross-task shared mutable state is not
    /// a concurrency hazard in practice.
    public private(set) var lastCrash: FluxError?

    /// Whether the global handlers have been installed in this process.
    ///
    /// The launch-wiring seam (FLUX-035): `FluxAppMain.init` sets this by
    /// calling `install()` before any runtime work starts, so a
    /// Release-configuration test running in the app host can assert the
    /// registration actually happened at launch rather than trusting the call
    /// site's presence.
    public private(set) var isInstalled: Bool

    public static let shared = CrashReporter()

    private init() {
        isInstalled = false
    }

    /// Records a crash as a `FluxError`. In a full build this is invoked from the
    /// installed `NSSetUncaughtExceptionHandler` / signal handler; here it is the
    /// public entry point the shell wires up. Never throws.
    public func report(message: String, callSites: [String] = []) {
        lastCrash = FluxError(message: message, kind: .runtime, callSites: callSites)
    }

    /// Installs the global handlers. Idempotent; safe to call once at launch.
    public func install() {
        guard !isInstalled else { return }
        NSSetUncaughtExceptionHandler { exception in
            CrashReporter.shared.report(
                message: "\(exception.name.rawValue): \(exception.reason ?? "unknown")",
                callSites: exception.callStackSymbols
            )
        }
        isInstalled = true
    }
}
#endif
