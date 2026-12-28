//  IOSNativeCapabilityHostSystem.swift
//  Caps 10 & 11 — DeepLink and Sensors for the iOS capability host (FLUX-088
//  slice 45): a real `UIApplication` URL open on the main actor and the three
//  CoreMotion availability probes. The dispatch facade lives in
//  `IOSNativeCapabilityHost.swift`.

import Foundation
import UIKit
import CoreMotion
import FluxHost

extension IOSNativeCapabilityHost {
    /// Real UIApplication URL open. Signal 44 (well-known deep-link url signal)
    /// carries the url; the open is dispatched on the main actor.
    func deepLinkOpen(_ argument: FluxValue) throws -> FluxValue {
        guard case let .str(urlId) = argument, let raw = resolve(urlId),
              let url = URL(string: raw) else {
            throw VmError.typeMismatch(offset: 0)
        }
        MainActor.assumeIsolated {
            UIApplication.shared.open(url, options: [:], completionHandler: nil)
        }
        return .bool(true)
    }

    /// Real CoreMotion accelerometer availability probe.
    func sensorsAccelerometer() -> FluxValue {
        let manager = CMMotionManager()
        let available = manager.isAccelerometerAvailable
        return .bool(available)
    }

    /// Real CoreMotion magnetometer availability probe.
    func sensorsMagnetometer() -> FluxValue {
        let manager = CMMotionManager()
        let available = manager.isMagnetometerAvailable
        return .bool(available)
    }

    /// Real CoreMotion gyroscope availability probe.
    func sensorsGyroscope() -> FluxValue {
        let manager = CMMotionManager()
        let available = manager.isGyroAvailable
        return .bool(available)
    }
}
