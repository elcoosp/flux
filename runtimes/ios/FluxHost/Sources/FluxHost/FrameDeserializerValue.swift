//  FrameDeserializerValue.swift
//  Value decoding for the Flux wire format (Appendix D §D.5), extracted from
//  `FrameDeserializer.swift` (FLUX-088 slice 42): the `FluxValue` leaf reader
//  including the implicit `string_id -> FluxValue.str` rule. The decoder
//  facade and frame-kind dispatch live in `FrameDeserializer.swift`.

extension FrameDeserializer {
    // MARK: - Value

    /// Decodes a `Value` (Appendix D §D.5).
    static func decodeValue(_ r: inout ByteReader) throws -> FluxValue {
        let tag = try r.u8()
        switch tag {
        case 0x00: return .null
        case 0x01: return .int(try r.i64())
        case 0x02: return .float(try r.f64())
        case 0x03: return .bool(try r.u8() != 0)
        case 0x04: return .str(try r.u32())
        case 0x05: return .handlerRef(try r.u32())
        case 0x06:
            let count = try r.count("value.list.count")
            var items = ContiguousArray<FluxValue>()
            items.reserveCapacity(Int(count))
            for _ in 0..<count { items.append(try decodeValue(&r)) }
            return .list(Array(items))
        case 0x07:
            let count = try r.count("value.record.count")
            var fields = ContiguousArray<(UInt16, FluxValue)>()
            fields.reserveCapacity(Int(count))
            for _ in 0..<count {
                let propIdx = try r.u16()
                let value = try decodeValue(&r)
                fields.append((propIdx, value))
            }
            return .record(Array(fields))
        case let t:
            throw WireError.unknownTag(offset: r.offset - 1, tag: t)
        }
    }
}
