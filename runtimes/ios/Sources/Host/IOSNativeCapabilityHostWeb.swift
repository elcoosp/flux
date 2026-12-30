//  IOSNativeCapabilityHostWeb.swift
//  Cap 12 — WebView (FLUX-048): the real WebKit bodies for the host↔web escape
//  hatch, behind the same `NativeCapabilityHost` seam as the other concrete
//  capabilities. The live sandboxed webviews are mounted by the `WebHostView`
//  adapter kit and registered in `WebHostBridge`; these bodies resolve the call
//  against the bridge's primary web content.
//
//  `load` (12,1) and `sendMessage` (12,3) are request-style: the WebKit call is
//  issued synchronously (fire-and-forget, like `DeepLink.open`) and the cell
//  settles immediately. `evaluate` (12,2) is NOT handled here — the JS result
//  only exists after an async WebKit run, so the executor's stash entry +
//  `WebHostAsyncResolver` own it (see `WebHostCapabilities.swift`); `handles`
//  reports `false` for it and `call` denies it defensively.
//
//  With no `WebHost` mounted — or an unresolvable argument id — the body
//  degrades to a typed `VmError` (CAPABILITY_DENIED), never a crash (ADR-0057).

import FluxHost
import FluxUIKit

extension IOSNativeCapabilityHost {
    /// Whether this host provides a real WebKit body: `load` and `sendMessage`
    /// issue real calls synchronously; `evaluate` settles through the executor's
    /// async resolver instead.
    func handlesWeb(capId: UInt32, methodId: UInt16) -> Bool {
        capId == 12 && (methodId == 1 || methodId == 3)
    }

    /// WebView method dispatch for the synchronous request-style ops.
    /// `CALL_CAP` arguments are packed positionally (`fields[0]` = first arg).
    func webCall(
        _ methodId: UInt16,
        _ argument: FluxValue,
        _ signals: inout SignalStore,
        _ cellId: UInt32
    ) throws {
        guard case let .record(fields) = argument, !fields.isEmpty,
              case let .str(argId) = fields[0].value,
              let text = resolve(argId) else {
            throw VmError.capabilityDenied(offset: 0)
        }
        // WebKit views are MainActor-isolated; the reactive core runs on the
        // main actor (ADR-0027), so the assumption holds (mirrors DeepLink.open).
        switch methodId {
        case 1:
            MainActor.assumeIsolated {
                WebHostBridge.shared.load(text)
            }
            signals.write(cellId, argument)
        case 3:
            MainActor.assumeIsolated {
                WebHostBridge.shared.post(text)
            }
            signals.write(cellId, .bool(true))
        default:
            throw VmError.capabilityDenied(offset: 0)
        }
    }
}
