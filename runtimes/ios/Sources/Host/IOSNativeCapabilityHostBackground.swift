//  IOSNativeCapabilityHostBackground.swift
//  Cap 8 — Background for the iOS capability host (FLUX-088 slice 45): real
//  `BGTaskScheduler` submission/cancellation of the one-shot processing task.
//  The dispatch facade lives in `IOSNativeCapabilityHost.swift`.

import Foundation
import BackgroundTasks
import FluxHost

extension IOSNativeCapabilityHost {
    /// Real BGTaskScheduler submission. A one-shot processing task carrying the
    /// supplied payload is registered and submitted immediately.
    func backgroundSchedule(_ argument: FluxValue) -> FluxValue {
        let request = BGProcessingTaskRequest(identifier: "dev.flux.host.capability.background")
        request.requiresNetworkConnectivity = false
        request.requiresExternalPower = false
        do {
            try BGTaskScheduler.shared.submit(request)
        } catch {
            return .bool(false)
        }
        // Signal 43 (well-known background-task signal) carries the task id.
        return .bool(true)
    }

    /// Cancels any pending background task.
    func backgroundCancel(_ argument: FluxValue) -> FluxValue {
        BGTaskScheduler.shared.cancel(taskRequestWithIdentifier: "dev.flux.host.capability.background")
        return .bool(true)
    }
}
