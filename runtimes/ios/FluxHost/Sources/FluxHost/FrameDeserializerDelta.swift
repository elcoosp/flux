//  FrameDeserializerDelta.swift
//  Delta (patch) frame decoding for the Flux wire format (Appendix D),
//  extracted from `FrameDeserializer.swift` (FLUX-088 slice 42). The
//  facade that dispatches to it lives in `FrameDeserializer.swift`.

extension FrameDeserializer {
    static func decodeDelta(_ r: inout ByteReader, version: UInt8) throws -> FluxFrame {
        // Payload after the 6-byte header: seq, flags, then three u16 counts.
        let seq = try r.u32()
        let flags = try r.u8()
        let handlerCount = try r.count("delta.handler_count")
        let (patches, strings) = try decodeDeltaSections(&r)
        // Handler (closure) section (Appendix D §D.12, Gap G1) — always present
        // as a self-describing blob + HandlerDef stream. Validate the decoded count
        // against `handlerCount` from the D.1 header (T-316.6): a mismatch means
        // the server and host disagree on the frame layout.
        let handlers = try decodeHandlerSection(&r)
        if handlers.count != Int(handlerCount) {
            throw WireError.handlerCountMismatch(
                expected: Int(handlerCount),
                actual: handlers.count
            )
        }
        let signalMeta = try decodeDeltaSignalMeta(&r, flags: flags)
        return FluxFrame(
            version: version,
            seq: seq,
            flags: flags,
            root: nil,
            nodes: [:],
            patches: patches,
            handlers: handlers,
            strings: strings,
            state: [],
            files: [],
            componentNames: [],
            signalMeta: signalMeta
        )
    }

    /// The patch + string-delta sections (Appendix D §D.1: three counted
    /// streams; the handler count is validated by the caller).
    private static func decodeDeltaSections(
        _ r: inout ByteReader
    ) throws -> ([Patch], [StringEntry]) {
        let patchCount = try r.count("delta.patch_count")
        let strCount = try r.count("delta.string_count")
        var patches: [Patch] = []
        patches.reserveCapacity(Int(patchCount))
        for _ in 0..<patchCount {
            patches.append(try decodePatch(&r))
        }
        var strings: [StringEntry] = []
        strings.reserveCapacity(Int(strCount))
        for _ in 0..<strCount {
            strings.append(try decodeStringEntry(&r))
        }
        return (patches, strings)
    }

    /// ADR-0027 (FA-IRWIRE): `signal_meta` trails a Delta directly (no marker
    /// byte, unlike Init) only when its `flags` carry
    /// `FLAG_NODE_HAS_SIGNAL_DEPS`; the encoder emits the section immediately
    /// after the handler blob in that case (Appendix D §T13).
    private static func decodeDeltaSignalMeta(
        _ r: inout ByteReader,
        flags: UInt8
    ) throws -> [UInt32: NodeSignalMeta] {
        var signalMeta: [UInt32: NodeSignalMeta] = [:]
        if (flags & FrameKind.flagNodeHasSignalDeps) != 0 {
            signalMeta = try decodeSignalMetaSection(&r)
        }
        return signalMeta
    }

    /// Decodes an `Error` frame (Appendix D §D.12.3).
    ///
    /// The Rust encoder lays out `seq(u32) | message(u16-len UTF-8) |
    /// has_span(u8) | span?`; a `span` is present only when `has_span != 0`.
    /// There is deliberately no diagnostics array on the wire — the handoff's
    /// assumed `diagnostics: [String]` field does not exist in the encoder.
}
