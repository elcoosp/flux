//  FrameDeserializerError.swift
//  Error frame decoding for the Flux wire format (Appendix D),
//  extracted from `FrameDeserializer.swift` (FLUX-088 slice 42). The
//  facade that dispatches to it lives in `FrameDeserializer.swift`.

extension FrameDeserializer {
    static func decodeError(_ r: inout ByteReader, version: UInt8) throws -> FluxFrame {
        let seq = try r.u32()
        let msgLen = Int(try r.count("error.msg.len"))
        let message = try r.utf8(msgLen)
        let hasSpan = try r.u8()
        let span: FluxSpan? = (hasSpan != 0) ? try decodeSpan(&r) : nil
        let excerpt: WireErrorExcerpt? = (try r.u8() != 0) ? try decodeExcerpt(&r) : nil
        return FluxFrame(
            version: version,
            seq: seq,
            flags: FrameKind.errorByte,
            root: nil,
            nodes: [:],
            patches: [],
            handlers: [],
            strings: [],
            state: [],
            files: [],
            componentNames: [],
            signalMeta: [:],
            error: ServerError(message: message, span: span, excerpt: excerpt),
            isControl: false
        )
    }

    /// Builds a no-op `FluxFrame` for housekeeping frames that carry no tree
    /// data (`Heartbeat` 0x05, `InternString` 0x07, `StringInterned` 0x08).
    /// The executor short-circuits these before touching the live tree.
}
