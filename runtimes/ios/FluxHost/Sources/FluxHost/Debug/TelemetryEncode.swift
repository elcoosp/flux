//  TelemetryEncode.swift
//  Primitive + per-event-family encoders for debug telemetry (Appendix D
//  §D.12), extracted from `Telemetry.swift` (FLUX-088 slice 44): every
//  per-event union arm is its own function so each stays ≤40 lines while the
//  byte layout stays bit-identical to `flux_ir_serde::TelemetryEvent::
//  encode_into`. The event model lives in `Telemetry.swift`.

import Foundation

/// Encodes a UTF-8 string as a little-endian `u16` length prefix + bytes (matches Rust `encode_str`).
func encodeStr(into data: inout Data, _ value: String) {
    let bytes = Data(value.utf8)
    data.append(contentsOf: UInt16(bytes.count).bytesLE())
    data.append(bytes)
}

/// Encodes a `FluxValue` into `data` per Appendix D §D.5.
func encodeValue(_ value: FluxValue, into data: inout Data) {
    data.append(value.tag)
    switch value {
    case .null:
        break
    case let .int(v):
        data.append(contentsOf: v.bytesLE())
    case let .float(v):
        data.append(contentsOf: v.bitPattern.bytesLE())
    case let .bool(v):
        data.append(v ? 1 : 0)
    case let .str(id):
        data.append(contentsOf: id.bytesLE())
    case let .handlerRef(id):
        data.append(contentsOf: id.bytesLE())
    case let .list(items):
        data.append(contentsOf: UInt16(items.count).bytesLE())
        for item in items {
            encodeValue(item, into: &data)
        }
    case let .record(fields):
        data.append(contentsOf: UInt16(fields.count).bytesLE())
        for (index, field) in fields {
            data.append(contentsOf: index.bytesLE())
            encodeValue(field, into: &data)
        }
    }
}

extension TelemetryEvent {
    /// Tag `0x01` — one VM instruction step (Appendix D §D.12 §2.2).
    static func encodeVMStep(
        _ offset: UInt32,
        _ opcode: UInt8,
        _ registers: [FluxValue],
        _ gas: UInt32,
        into body: inout Data
    ) {
        body.append(0x01)
        body.append(contentsOf: offset.bytesLE())
        body.append(opcode)
        for reg in registers.prefix(16) {
            encodeValue(reg, into: &body)
        }
        body.append(contentsOf: gas.bytesLE())
    }

    /// Tag `0x02` — one signal write and the effects it triggered.
    static func encodeSignalWrite(
        _ id: UInt32,
        _ oldV: FluxValue,
        _ newV: FluxValue,
        _ effects: [UInt32],
        into body: inout Data
    ) {
        body.append(0x02)
        body.append(contentsOf: id.bytesLE())
        encodeValue(oldV, into: &body)
        encodeValue(newV, into: &body)
        body.append(contentsOf: UInt16(effects.count).bytesLE())
        for effect in effects {
            body.append(contentsOf: effect.bytesLE())
        }
    }

    /// Tag `0x03` — one reconciler view mutation (with optional geometry).
    static func encodeViewMutation(
        _ node: UInt32,
        _ native: UInt64,
        _ parent: UInt32,
        _ kind: UInt8,
        _ frame: Rect?,
        _ name: String,
        into body: inout Data
    ) {
        body.append(0x03)
        body.append(contentsOf: node.bytesLE())
        body.append(contentsOf: native.bytesLE())
        body.append(contentsOf: parent.bytesLE())
        body.append(kind)
        if let rect = frame {
            body.append(0x01)
            body.append(contentsOf: rect.x.bitPattern.bytesLE())
            body.append(contentsOf: rect.y.bitPattern.bytesLE())
            body.append(contentsOf: rect.width.bitPattern.bytesLE())
            body.append(contentsOf: rect.height.bitPattern.bytesLE())
        } else {
            body.append(0x00)
        }
        let nameBytes = Data(name.utf8)
        body.append(contentsOf: UInt32(nameBytes.count).bytesLE())
        body.append(nameBytes)
    }

    /// Tag `0x04` — a handler invocation start/end marker.
    static func encodeHandlerInvocation(
        _ handler: UInt32,
        _ isStart: Bool,
        _ gas: UInt32?,
        into body: inout Data
    ) {
        body.append(0x04)
        body.append(contentsOf: handler.bytesLE())
        body.append(isStart ? 1 : 0)
        if let g = gas {
            body.append(0x01)
            body.append(contentsOf: g.bytesLE())
        } else {
            body.append(0x00)
        }
    }

    /// Tag `0x05` — an outbound `Http` request (FLUX-047/FLUX-060).
    static func encodeNetworkRequest(
        _ reqId: UInt32,
        _ method: String,
        _ url: String,
        _ reqBody: String?,
        _ capId: UInt32,
        into body: inout Data
    ) {
        body.append(0x05)
        body.append(contentsOf: reqId.bytesLE())
        encodeStr(into: &body, method)
        encodeStr(into: &body, url)
        if let b = reqBody {
            body.append(0x01)
            encodeStr(into: &body, b)
        } else {
            body.append(0x00)
        }
        body.append(contentsOf: capId.bytesLE())
    }

    /// Tag `0x06` — a resolved `Http` response paired with its request.
    static func encodeNetworkResponse(
        _ reqId: UInt32,
        _ status: UInt16,
        _ latency: UInt32,
        _ respBody: String?,
        _ kind: UInt8,
        into body: inout Data
    ) {
        body.append(0x06)
        body.append(contentsOf: reqId.bytesLE())
        body.append(contentsOf: status.bytesLE())
        body.append(contentsOf: latency.bytesLE())
        if let b = respBody {
            body.append(0x01)
            encodeStr(into: &body, b)
        } else {
            body.append(0x00)
        }
        body.append(kind)
    }
}

extension FixedWidthInteger {
    /// Little-endian byte representation.
    func bytesLE() -> [UInt8] {
        withUnsafeBytes(of: self.littleEndian) { Array($0) }
    }
}
