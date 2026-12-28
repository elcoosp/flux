//  Telemetry.swift
//  Debug telemetry vocabulary (Appendix D §D.12): the event/command model
//  emitted by the host runtime, raw, host → server.
//
//  Mirrors `flux_ir_serde::TelemetryEvent` (Appendix D §D.12 §2.2). Source-span
//  enrichment happens server-side, so these carry raw IDs only.
//
//  Split into single-responsibility modules (FLUX-088 slice 44): this file is
//  the event model — the `Rect` geometry, the sink protocol, and the
//  `TelemetryEvent` union whose per-event-family encoders live in
//  `TelemetryEncode.swift` (bit-identical to the Rust `encode_into`). The
//  batching bridge and the DevTools channel live in `TelemetryBridge.swift`,
//  and the DevTools → host command union in `TelemetryCommand.swift`.

import Foundation
import os.log

/// A rectangle in native-view coordinates, carried by view-mutation telemetry.
public struct Rect: Sendable, Equatable {
    public var x: Float
    public var y: Float
    public var width: Float
    public var height: Float

    public init(x: Float, y: Float, width: Float, height: Float) {
        self.x = x
        self.y = y
        self.width = width
        self.height = height
    }
}

/// Receives telemetry events from the host VM / signal graph.
public protocol VMTelemetrySink: AnyObject {
    /// Receives one decoded telemetry event from the host VM / signal graph.
    func emit(_ event: TelemetryEvent)
}

/// A debug telemetry event emitted by the host runtime (raw, host → server).
public enum TelemetryEvent: Sendable {
    /// Emitted after each VM instruction executes.
    case vmStep(bytecodeOffset: UInt32, opcode: UInt8, registers: [FluxValue], gasRemaining: UInt32)
    /// Emitted when a signal's value changes.
    case signalWrite(signalId: UInt32, oldValue: FluxValue, newValue: FluxValue, triggeredEffectIds: [UInt32])
    /// Emitted when the reconciler mutates a native view.
    case viewMutation(nodeId: UInt32, nativeViewId: UInt64, parentId: UInt32, mutationKind: UInt8, frame: Rect?, componentName: String)
    /// Emitted when a handler starts or finishes.
    case handlerInvocation(handlerId: UInt32, isStart: Bool, gasUsed: UInt32?)

    /// Emitted when the `Http` capability (FLUX-047) issues a request, so the
    /// DevTools network inspector (FLUX-060) shows outbound traffic. Byte layout
    /// matches `flux_ir_serde::TelemetryEvent::NetworkRequest` (tag `0x05`).
    case networkRequest(requestId: UInt32, method: String, url: String, body: String?, capabilityId: UInt32)

    /// Emitted when a pending `Http` request resolves, so the inspector can pair
    /// it with its `networkRequest`. Byte layout matches
    /// `flux_ir_serde::TelemetryEvent::NetworkResponse` (tag `0x06`).
    /// `resultKind` is `0`=Pending, `1`=Ready, `2`=Error (ADR-0044 cell state).
    case networkResponse(requestId: UInt32, statusCode: UInt16, latencyMs: UInt32, body: String?, resultKind: UInt8)

    /// Encodes this event as a union body (no frame header, no length prefix).
    /// Bit-identical to `flux_ir_serde::TelemetryEvent::encode_into` (Appendix D §D.12):
    /// the batch frame already carries `event_count`, so each event is written
    /// verbatim and decoded directly by `TelemetryEvent::decode_from`.
    func encode(into data: inout Data) {
        var body = Data()
        encodeBody(into: &body)
        data.append(contentsOf: UInt32(body.count).bytesLE())
        data.append(body)
    }

    /// The union arm dispatch: each family delegates to its per-event encoder
    /// in `TelemetryEncode.swift`, which writes the tag and its fields verbatim
    /// (Appendix D §D.12: every event is length-prefixed with a `u32`
    /// little-endian covering the tag and all fields that follow, so the
    /// decoder can skip an unknown event cleanly).
    private func encodeBody(into body: inout Data) {
        switch self {
        case let .vmStep(offset, opcode, registers, gas):
            TelemetryEvent.encodeVMStep(offset, opcode, registers, gas, into: &body)
        case let .signalWrite(id, oldV, newV, effects):
            TelemetryEvent.encodeSignalWrite(id, oldV, newV, effects, into: &body)
        case let .viewMutation(node, native, parent, kind, frame, name):
            TelemetryEvent.encodeViewMutation(node, native, parent, kind, frame, name, into: &body)
        case let .handlerInvocation(handler, isStart, gas):
            TelemetryEvent.encodeHandlerInvocation(handler, isStart, gas, into: &body)
        case let .networkRequest(reqId, method, url, reqBody, capId):
            TelemetryEvent.encodeNetworkRequest(reqId, method, url, reqBody, capId, into: &body)
        case let .networkResponse(reqId, status, latency, respBody, kind):
            TelemetryEvent.encodeNetworkResponse(reqId, status, latency, respBody, kind, into: &body)
        }
    }

    /// Encodes this event into a full `Telemetry` frame (Appendix D §D.12).
    func toFrameBytes(version: UInt8 = 0x02) -> Data {
        var data = Data()
        data.append(contentsOf: FluxTelemetryMagic.bytesLE())
        data.append(version)
        data.append(0x10) // FRAME_TELEMETRY
        data.append(contentsOf: UInt16(1).bytesLE()) // event_count
        self.encode(into: &data)
        return data
    }
}

/// The `MAGIC` header for every Flux wire frame (Appendix D §D.1).
let FluxTelemetryMagic: UInt32 = 0x465C_5558
