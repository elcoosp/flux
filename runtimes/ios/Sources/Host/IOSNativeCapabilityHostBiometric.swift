//  IOSNativeCapabilityHostBiometric.swift
//  Cap 7 — Biometric for the iOS capability host (FLUX-088 slice 45): a real
//  `LocalAuthentication` device-owner gate that degrades to `false` instead of
//  crashing (ADR-0057). The dispatch facade lives in
//  `IOSNativeCapabilityHost.swift`.

import Foundation
import LocalAuthentication
import FluxHost

extension IOSNativeCapabilityHost {
    /// Real LocalAuthentication device-owner gate. Returns `false` when biometry is
    /// unavailable or the user cancels — never a crash (ADR-0057). Mirrors the
    /// Android host's degrade-to-non-authenticated result.
    func biometricAuthenticate() -> FluxValue {
        let context = LAContext()
        var error: NSError?
        guard context.canEvaluatePolicy(.deviceOwnerAuthenticationWithBiometrics, error: &error) else {
            return .bool(false)
        }
        let semaphore = DispatchSemaphore(value: 0)
        // A reference-type box so the @escaping completion can publish its result
        // back to the synchronous caller.
        let outcome = OutcomeBox()
        context.evaluatePolicy(.deviceOwnerAuthenticationWithBiometrics,
                                localizedReason: "Confirm it's you to continue") { success, _ in
            outcome.value = success
            semaphore.signal()
        }
        semaphore.wait()
        return .bool(outcome.value)
    }
}
