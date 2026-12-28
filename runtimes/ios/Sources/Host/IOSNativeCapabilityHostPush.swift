//  IOSNativeCapabilityHostPush.swift
//  Cap 6 — Push for the iOS capability host (FLUX-088 slice 45): real
//  `UNUserNotificationCenter` authorization and live settings, resolved
//  synchronously with the outcome surfaced through the well-known signal.
//  The dispatch facade lives in `IOSNativeCapabilityHost.swift`.

import Foundation
import UserNotifications
import FluxHost

extension IOSNativeCapabilityHost {
    /// Real UNUserNotificationCenter authorization request; the granted state is
    /// surfaced through signal 42 so the UI can react.
    func pushRequestAuthorization() -> FluxValue {
        let center = UNUserNotificationCenter.current()
        center.requestAuthorization(options: [.alert, .sound, .badge]) { [weak self] granted, _ in
            // Outcome lands in signal 42 (well-known push-token signal) as a boolean.
            // `pushAuthorized` is `nonisolated(unsafe)`: single-writer (this
            // completion), read from the main-actor-confined callers. Writing
            // it directly here avoids sending the completion's `granted`
            // parameter across an isolation boundary (rejected by Swift 6.0).
            self?.pushAuthorized = granted
        }
        // Synchronous result: the request was dispatched (a real OS call was made).
        return .bool(true)
    }

    /// Reads the live notification settings (authorized / denied / notDetermined).
    /// Uses the completion-handler form so `call` stays synchronous.
    func pushStatus() -> FluxValue {
        let center = UNUserNotificationCenter.current()
        let semaphore = DispatchSemaphore(value: 0)
        let outcome = OutcomeBox()
        center.getNotificationSettings { settings in
            outcome.value = settings.authorizationStatus == .authorized
            semaphore.signal()
        }
        semaphore.wait()
        return .bool(outcome.value)
    }
}
