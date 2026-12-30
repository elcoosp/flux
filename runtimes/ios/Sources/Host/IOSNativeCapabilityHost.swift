//  IOSNativeCapabilityHost.swift
//  Real device-OS capability bodies for Flux on iOS (FLUX-045).
//
//  This is the concrete `NativeCapabilityHost` implementation for the iOS app
//  shell. It performs *real* OS calls (UIKit / UserNotifications / LocalAuthentication
//  / CoreMotion / FileManager / UIApplication) — never dev-safe stubs. The pure
//  `FluxHost` core stays Foundation-only so its unit tests run on the simulator
//  without a device; the real OS surface is injected here at app launch
//  (`FluxAppMain` sets `CapabilityRegistry.realNativeHost = IOSNativeCapabilityHost()`).
//
//  Synchronous-by-design: each capability performs a genuine OS query/writes the
//  document store and resolves a result cell immediately. Push authorization and
//  deep-link open are request-style calls whose *outcome* lands in a downstream
//  signal when the system acknowledges (mirroring the Android host, which likewise
//  reports the dispatch synchronously and the result asynchronously). Where an OS
//  API is inherently async (UNUserNotificationCenter authorization, UIApplication.open),
//  the request is issued synchronously and the resulting state is surfaced through
//  the capability's well-known signal (42 / 44).
//
//  Split into single-responsibility modules (FLUX-088 slice 45): this file is
//  the dispatch facade — the class state, the [NativeCapabilityHost] entry
//  points and the two shared helpers — while each capability family lives in
//  its own `IOSNativeCapabilityHost{Push,Biometric,Background,Files,System}.swift`
//  extension module. The stored state is module-internal (was `private`) so
//  those extension files can drive it; the public API surface is unchanged.

import Foundation
import UIKit
import UserNotifications
import LocalAuthentication
import CoreMotion
import BackgroundTasks
import FluxHost

/// Real native capability host for iOS. The seam (`NativeCapabilityHost`) is
/// non-isolated so it can be invoked from the VM runner's `CapabilityImpl`
/// closures; the only main-actor OS entry point (`UIApplication.shared.open`) is
/// wrapped in `MainActor.assumeIsolated`. The reactive core runs on the main
/// actor (ADR-0027), so that assumption holds. Mutable state (`table`,
/// `pushAuthorized`) is `nonisolated(unsafe)` — single-writer, main-actor-confined
/// in practice, mirroring `FluxExecutor.permissionChecker`.
public final class IOSNativeCapabilityHost: NativeCapabilityHost {
    /// The live string table, seeded by the app shell (`FluxAppMain`) so this host
    /// can resolve interned path/url ids the VM passes in and intern real result
    /// text. The pure `FluxHost` core has no global table; the app shell owns it.
    nonisolated(unsafe) var table: MaterializationStringTable

    /// Mirrors the last push-authorization outcome (set from the
    /// `UNUserNotificationCenter` completion, which fires off the main actor).
    nonisolated(unsafe) var pushAuthorized: Bool = false

    /// Creates the host with the live `MaterializationStringTable` the executor resolves against.
    public init(table: MaterializationStringTable = MaterializationStringTable()) {
        self.table = table
    }

    /// Interns `text` into `table`, returning the canonical id (FNV-1a). Real
    /// result strings (push token, file content) round-trip through this so the
    /// wire layer can de-reference them. Mirrors `StringResolver.intern`.
    func intern(_ text: String) -> UInt32 {
        var hash: UInt32 = 2_166_136_261 // FNV-1a offset basis
        let prime: UInt32 = 16_777_619
        for byte in text.utf8 {
            hash ^= UInt32(byte)
            hash = hash &* prime
        }
        table.store(id: hash, value: text)
        return hash
    }

    /// Resolves an interned `id` to its text, or `nil` if unknown.
    func resolve(_ id: UInt32) -> String? {
        table.lookup(id)
    }

    /// Whether this host provides a real body for `(capId, methodId)`.
    public func handles(_ capId: UInt32, _ methodId: UInt16) -> Bool {
        switch (capId, methodId) {
        case (6, 1), (6, 2),
             (7, 1),
             (8, 1), (8, 2),
             (9, 1), (9, 2), (9, 3),
             (10, 1),
             (11, 1), (11, 2), (11, 3),
             // FLUX-048: the WebView bridge's request-style ops (`evaluate`
             // settles through the executor's async resolver instead).
             (12, 1), (12, 3):
            return true
        default:
            return false
        }
    }

    /// Performs the real OS call and resolves a result cell. Throws a typed
    /// `VmError` (CAPABILITY_DENIED) when the OS gate is not met.
    public func call(_ capId: UInt32, _ methodId: UInt16, _ argument: FluxValue, _ signals: inout SignalStore) throws -> UInt32 {
        let id = signals.allocateCell()
        switch (capId, methodId) {
        case (6, 1): signals.write(id, pushRequestAuthorization())   // Push.requestAuthorization
        case (6, 2): signals.write(id, pushStatus())                 // Push.status
        case (7, 1): signals.write(id, biometricAuthenticate())     // Biometric.authenticate
        case (8, 1): signals.write(id, backgroundSchedule(argument)) // Background.schedule
        case (8, 2): signals.write(id, backgroundCancel(argument))  // Background.cancel
        case (9, 1): signals.write(id, try fileSystemWrite(argument, &signals))
        case (9, 2): signals.write(id, try fileSystemRead(argument, &signals))
        case (9, 3): signals.write(id, try fileSystemDelete(argument, &signals))
        case (10, 1): signals.write(id, try deepLinkOpen(argument))     // DeepLink.open
        case (11, 1): signals.write(id, sensorsAccelerometer())     // Sensors.accelerometer
        case (11, 2): signals.write(id, sensorsMagnetometer())      // Sensors.magnetometer
        case (11, 3): signals.write(id, sensorsGyroscope())         // Sensors.gyroscope
        case (12, 1), (12, 3): try webCall(methodId, argument, &signals, id) // WebView bridge (FLUX-048)
        default:
            throw VmError.capabilityDenied(offset: 0)
        }
        return id
    }

    // MARK: Helpers

    /// Minimal reference box for passing an auth result out of an @escaping
    /// closure (shared by the Push-status and Biometric extensions).
    final class OutcomeBox: @unchecked Sendable {
        var value: Bool = false
    }

    /// `prop_index_for_name` (FNV-1a over the prop name, masked to u16) — must
    /// match the server's `flux_ir::lower::prop_index_for_name` and every host kit.
    func propIndexForName(_ name: String) -> UInt16 {
        var hash: UInt32 = 2_166_136_261
        let prime: UInt32 = 16_777_619
        for byte in name.utf8 {
            hash ^= UInt32(byte)
            hash = hash &* prime
        }
        return UInt16(hash & 0xFFFF)
    }

    /// Audit H7: masked into a reserved range below the allocator's 1_000_000
    /// ceiling; `&+` prevents the trapping overflow on unmasked FNV hashes.
    func fileSignalID(_ pathId: UInt32) -> UInt32 {
        900_000 &+ (pathId % 90_000)
    }
}
