//  CrashReporterReleaseTests.swift
//  FLUX-035: the launch-wired release crash reporter.
//
//  The row's acceptance criterion (docs/issues/FLUX-035-release-crash-reporting.md,
//  Testing Decisions): "A forced release-path crash (test build) produces a
//  report carrying the component id / source reference." The reporter and its
//  `FluxAppMain` launch wiring live behind `#if !DEBUG` — dev telemetry
//  (ADR-0040) and release crash reporting never mix — so these tests are
//  themselves release-path code:
//
//  * The standard Debug gate (`ios-check.yml` `xcodebuild test`) compiles this
//    file to nothing, by design.
//  * A Release-configuration test run (`xcodebuild test -configuration
//    Release`) executes them in the app host: `FluxAppMain.init` has already
//    run by the time a unit test executes, so the launch-wiring assertion
//    exercises the real registration seam, not a re-invocation of it.
//  * `ios-check.yml` additionally carries the Release-configuration compile
//    gate, which machine-compiles the `#if !DEBUG` blocks (reporter, wiring,
//    and this file) on every `runtimes/ios` change.

import XCTest

#if !DEBUG
@testable import FluxApp
@testable import FluxHost

final class CrashReporterReleaseTests: XCTestCase {
    /// The app host launched `FluxAppMain` before this test bundle loaded, and
    /// its `init` must have registered the global handler (FLUX-035: "The
    /// handler registration is a one-line shell call at `FluxApp` launch").
    /// Asserting observable state — not the call site's text — is what makes
    /// this a wiring test: an unwired reporter leaves `isInstalled == false`
    /// and this test fails.
    func testLaunchWiringInstallsTheReleaseCrashReporter() {
        XCTAssertTrue(
            CrashReporter.shared.isInstalled,
            "FluxAppMain.init must install the release crash reporter at launch"
        )
    }

    /// A release-path crash report maps into the PRD-K `FluxError` shape with
    /// the crash's stack symbols carried as the source references — the row's
    /// "report carrying the component id / source reference".
    func testReportMapsCrashIntoFluxErrorWithSourceReferences() {
        let callSites = [
            "0 FluxApp 0x0000000100001234 FluxAppmain + 4",
            "0 FluxApp 0x0000000100005678 main + 12",
        ]
        CrashReporter.shared.report(
            message: "NSInvalidArgumentException: unrecognized selector sent to instance",
            callSites: callSites
        )

        let crash = CrashReporter.shared.lastCrash
        XCTAssertNotNil(crash, "report must record the crash")
        XCTAssertEqual(crash?.kind, .runtime, "a release crash is a runtime-kind FluxError")
        XCTAssertEqual(
            crash?.message,
            "NSInvalidArgumentException: unrecognized selector sent to instance",
            "the report carries the crash message"
        )
        XCTAssertEqual(
            crash?.callSites,
            callSites,
            "the report carries the stack symbols as source references"
        )
        XCTAssertNil(crash?.span, "a raw release crash has no wire span")
        XCTAssertNil(crash?.excerpt, "a raw release crash has no server excerpt")
    }

    /// `install()` is documented idempotent: a second call (defensive shell or
    /// future second entry) must not reinstall or drop the registration.
    func testInstallIsIdempotent() {
        CrashReporter.shared.install()
        XCTAssertTrue(CrashReporter.shared.isInstalled, "first install registers")

        CrashReporter.shared.install()
        XCTAssertTrue(CrashReporter.shared.isInstalled, "second install is a no-op")
    }
}
#endif