package dev.flux.host.wire

/**
 * Handler (closure) section decoding for [FrameDeserializer] (FLUX-088 split):
 * the §D.12 shared bytecode blob + `HandlerDef` stream (Gap G1), the §D.8
 * per-handler `ClosureRef`, and the ADR-0057 trailing wire excerpt shared by
 * excerpt shared by the closure and error-frame readers. The section format is
 * pinned by the committed `fixtures/wire` binary fixture corpus
 * (`FrameDeserializerTest`, `wire-fixtures-gate.sh`).
 */

/**
 * Decodes the handler (closure) section (Appendix D §D.12, Gap G1).
 *  When the bytecode blob is empty, return immediately without reading
 *  a handler count — the encoder (D.12) writes no trailing count for an
 *  empty closure set, matching the Rust decoder's early return.
 */
internal fun FrameDeserializer.decodeHandlerSection(r: ByteReader, version: UByte): Pair<BytecodeBlob, List<HandlerDef>> {
    val blob = decodeBytecodeBlob(r)
    if (blob.len == 0) { return blob to emptyList() }
    val defs = ArrayList<HandlerDef>(0)
    val count = r.count("frame.closures")
    repeat(count) { defs.add(decodeHandlerDef(r, version)) }
    return blob to defs
}

/** Decodes the shared handler-bytecode blob (Appendix D §D.12) as a zero-copy window over the frame buffer. */
internal fun FrameDeserializer.decodeBytecodeBlob(r: ByteReader): BytecodeBlob {
    val len = r.u32().toInt()
    val offset = r.position
    r.bytes(len) // advance past the blob (no copy; the window references `r.data`)
    return BytecodeBlob(r.data, offset, len)
}

/** Decodes one `HandlerDef` (Appendix D §D.8): a `HandlerId` plus its `ClosureRef`. */
internal fun FrameDeserializer.decodeHandlerDef(r: ByteReader, version: UByte): HandlerDef {
    val id = r.u32().toUInt()
    val closure = decodeClosureRef(r)
    return HandlerDef(id, closure)
}

/** Decodes one §D.7 `ClosureRef`: hash, blob window, captured signals, source span, excerpt. */
internal fun FrameDeserializer.decodeClosureRef(r: ByteReader): ClosureRef {
    val hash = r.bytes(8)
    val offset = r.u32().toUInt()
    val len = r.u16().toUShort()
    val signalCount = r.u16()
    val signals = ArrayList<UInt>(signalCount)
    repeat(signalCount) { signals.add(r.u32().toUInt()) }
    // Appendix D §D.7: trailing source span (file_id, start, end).
    val span = FluxSpan(r.u32().toUInt(), r.u32().toUInt(), r.u32().toUInt())
    // ADR-0057: trailing server-computed excerpt (gated by `has`). The wire
    // always writes this flag (Rust `encode_closure_ref`), so it is read
    // unconditionally, matching the source-of-truth encoder.
    val excerpt = readWireExcerpt(r, "excerpt.snippet.len")
    return ClosureRef(hash, offset, len, signals, span, excerpt)
}

/**
 * Reads one ADR-0057 server-computed excerpt: the `has` flag byte followed by
 * (fileId, byteStart, byteEnd, line, col, count-prefixed snippet). Shared by
 * the §D.7 closure reader and the §D.12.3 error-frame reader, which differ
 * only in the count tag the snippet length is read under.
 */
internal fun FrameDeserializer.readWireExcerpt(r: ByteReader, countTag: String): FluxErrorExcerpt? {
    if (r.u8() == 0) return null
    return FluxErrorExcerpt(
        fileId = r.u32().toUInt(),
        byteStart = r.u32().toUInt(),
        byteEnd = r.u32().toUInt(),
        line = r.u16().toUShort(),
        col = r.u16().toUShort(),
        snippet = r.utf8(r.count(countTag)),
    )
}
