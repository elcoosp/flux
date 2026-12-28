//  FrameDeserializerHandler.swift
//  Closure/handler-section decoding for the Flux wire format (Appendix D
//  §D.10, G1 hot-swap), extracted from `FrameDeserializer.swift` (FLUX-088
//  slice 42): `ClosureRef`, its source excerpt, the `HandlerDef` union and
//  the whole handlers section. The decoder facade lives in
//  `FrameDeserializer.swift`.

extension FrameDeserializer {
    // MARK: - Closure / Handler

    /// Decodes the ADR-0027 (FA-IRWIRE) `signal_meta` section: a `u16` node
    /// count followed by, per node, `NodeSignalMeta` (Appendix D §T13).
    ///
    /// Layout (matching `flux-ir-serde::wire::encode_signal_meta_section`):
    /// ```
    /// node_count: u16
    /// for each node:
    ///   node_id:   u32
    ///   dep_count: u16
    ///   deps:      [u32; dep_count]
    ///   has_thunk: u8            // 1 ⇒ closure follows, 0 ⇒ none
    ///   thunk:     ClosureRef?   // present iff has_thunk == 1
    ///   layout_count: u16
    ///   layout:    [u16; layout_count]
    /// ```
    static func decodeSignalMetaSection(_ r: inout ByteReader) throws -> [UInt32: NodeSignalMeta] {
        let count = try r.u16()
        var out: [UInt32: NodeSignalMeta] = [:]
        out.reserveCapacity(Int(count))
        for _ in 0..<count {
            let nodeId = try r.u32()
            let depCount = try r.u16()
            var deps: [UInt32] = []
            deps.reserveCapacity(Int(depCount))
            for _ in 0..<depCount { deps.append(try r.u32()) }
            let thunkPresent = try r.u8()
            let thunk: ClosureRef? = (thunkPresent != 0) ? try decodeClosureRef(&r) : nil  // Audit D11: presence is != 0
            let layoutCount = try r.u16()
            var layout: [UInt16] = []
            layout.reserveCapacity(Int(layoutCount))
            for _ in 0..<layoutCount { layout.append(try r.u16()) }
            // FLUX-072 / ADR-0050: trailing `itemSlot` after layout (matches the Rust
            // `flux-ir-serde` encoder). `u8` present flag, then `u32` id when present.
            let itemSlotPresent = try r.u8()
            let itemSlot: UInt32? = (itemSlotPresent != 0) ? try r.u32() : nil  // Audit D11: presence is != 0
            out[nodeId] = NodeSignalMeta(deps: deps, thunk: thunk, layout: layout, itemSlot: itemSlot)
        }
        return out
    }

    /// Decodes a `ClosureRef` (Appendix D §D.7).
    static func decodeClosureRef(_ r: inout ByteReader) throws -> ClosureRef {
        let hash = try r.bytes(8)
        let bytecodeOffset = try r.u32()
        let bytecodeLen = try r.u16()
        let signalCount = try r.u16()
        var signals: [UInt32] = []
        signals.reserveCapacity(Int(signalCount))
        for _ in 0..<signalCount { signals.append(try r.u32()) }
        let span = try decodeSpan(&r)
        let excerpt: WireErrorExcerpt? = (try r.u8() != 0) ? try decodeExcerpt(&r) : nil
        return ClosureRef(
            hash: hash,
            bytecodeOffset: bytecodeOffset,
            bytecodeLen: bytecodeLen,
            signalCount: signalCount,
            signals: signals,
            span: span,
            excerpt: excerpt
        )
    }

    /// Decodes an ADR-0057 server-computed source excerpt (fileId, byte range,
    /// line, column, snippet).
    private static func decodeExcerpt(_ r: inout ByteReader) throws -> WireErrorExcerpt {
        let fileId = try r.u32()
        let byteStart = try r.u32()
        let byteEnd = try r.u32()
        let line = try r.u16()
        let column = try r.u16()
        let snippetLen = Int(try r.u16())
        let snippet = try r.utf8(snippetLen)
        return WireErrorExcerpt(fileId: fileId, byteStart: byteStart, byteEnd: byteEnd, line: UInt32(line), column: UInt32(column), snippet: snippet)
    }

    /// Decodes a `HandlerDef` (Appendix D §D.8).
    static func decodeHandlerDef(_ r: inout ByteReader) throws -> HandlerDef {
        let handlerId = try r.u32()
        let closure = try decodeClosureRef(&r)
        return HandlerDef(handlerId: handlerId, closure: closure, bytecode: nil)
    }

    /// Resolves handler definitions from the frame's shared handler section
    /// (Appendix D §D.12), producing `HandlerDef`s that carry their concrete
    /// bytecode. The section is a `u32` blob length followed by the raw
    /// bytecode, then a `u16` count of `(handlerId, ClosureRef)` entries whose
    /// `bytecode_offset`/`bytecode_len` index the blob. The caller only invokes
    /// this when the header declared `handlerCount > 0`.
    private static func decodeHandlerSection(
        _ r: inout ByteReader
    ) throws -> [HandlerDef] {
        let blobLen = try r.u32()
        let blob = try r.bytes(Int(blobLen))
        guard !blob.isEmpty else {
            // A zero-length blob with `handlerCount > 0` is contradictory; emit
            // no runnable handlers rather than fabricating bodies.
            return []
        }
        let count = try r.count("frame.closures")
        var resolved: [HandlerDef] = []
        resolved.reserveCapacity(Int(count))
        for _ in 0..<count {
            let handlerId = try r.u32()
            let closure = try decodeClosureRef(&r)
            let start = Int(closure.bytecodeOffset)
            let end = start + Int(closure.bytecodeLen)
            guard let slice = blob[safe: start..<end] else {
                throw WireError.unexpectedEnd(offset: start, needed: end - start, available: blob.count)
            }
            resolved.append(HandlerDef(handlerId: handlerId, closure: closure, bytecode: Array(slice)))
        }
        return resolved
    }
}
