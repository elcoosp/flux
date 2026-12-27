package dev.flux.host.wire

import dev.flux.host.FluxError
import dev.flux.host.FluxErrorExcerpt as HostExcerpt
import dev.flux.host.FluxErrorKind
import dev.flux.host.SourceSpan

/**
 * Error and control-frame decoding for [FrameDeserializer] (FLUX-088 split):
 * the §D.12.3 `Error` frame (what/why/how message + span + ADR-0057 excerpt,
 * surfaced as a banner while the last good tree stays on screen — Appendix E
 * §E.6) and the no-op housekeeping frames (heartbeat / intern-string /
 * string-interned) that carry no tree data.
 */

/**
 * Decodes an `Error` frame (Appendix D §D.12.3) into a [FluxFrame] carrying a
 * [FluxFrame.serverError], so the executor surfaces it as a banner while the
 * last good tree stays on screen (Appendix E §E.6). The server ships a
 * what/why/how message plus an ADR-0057 excerpt (path:line:col + snippet) when
 * source is available.
 */
internal fun FrameDeserializer.decodeError(r: ByteReader, version: UByte): FluxFrame {
    val seq = r.u32().toUInt()
    val msgLen = r.count("error.msg.len")
    val message = r.utf8(msgLen)
    val span = decodeErrorSpan(r)
    // ADR-0057: trailing server-computed excerpt (gated by `has`). The wire
    // always writes this flag (Rust `encode_closure_ref`), so read it
    // unconditionally, matching the source-of-truth encoder.
    val wireExcerpt = readWireExcerpt(r, "error.excerpt.snippet.len")
    val fluxError =
        FluxError(
            kind = FluxErrorKind.COMPILE,
            message = message,
            span = span?.let { SourceSpan(it.fileId, it.start, it.end) },
            excerpt =
                wireExcerpt?.let { ex ->
                    HostExcerpt(
                        path = "file ${ex.fileId}",
                        line = ex.line.toUInt(),
                        col = ex.col.toUInt(),
                        snippet = ex.snippet,
                    )
                },
        )
    return FluxFrame(
        version = version,
        seq = seq,
        fullTree = false,
        patches = emptyList(),
        root = null,
        strings = emptyList(),
        stateDelta = emptyList(),
        handlers = emptyList(),
        bytecodeBlob = null,
        extraNodes = emptyList(),
        signalMeta = emptyMap(),
        serverError = fluxError,
        isControl = false,
    )
}

/** Reads the error frame's optional §D.12.3 source span: a `has` byte then (file_id, start, end). */
private fun FrameDeserializer.decodeErrorSpan(r: ByteReader): FluxSpan? {
    val hasSpan = r.u8()
    return if (hasSpan != 0) {
        FluxSpan(r.u32().toUInt(), r.u32().toUInt(), r.u32().toUInt())
    } else {
        null
    }
}

/** Builds a no-op [FluxFrame] for housekeeping frames that carry no tree data. */
internal fun FrameDeserializer.controlFrame(version: UByte, kind: UByte): FluxFrame {
    return FluxFrame(
        version = version,
        seq = 0u,
        fullTree = false,
        patches = emptyList(),
        root = null,
        strings = emptyList(),
        stateDelta = emptyList(),
        handlers = emptyList(),
        bytecodeBlob = null,
        extraNodes = emptyList(),
        signalMeta = emptyMap(),
        serverError = null,
        isControl = true,
    )
}
