package dev.flux.host.wire

/**
 * Delta (patch) frame decoding for [FrameDeserializer] (FLUX-088 split):
 * Appendix D §D.1 + §D.2 — the u16-count header (version-dispatched via
 * `ByteReader.count`), the patch stream, the string delta, the handler
 * section, the header-count cross-check (T-316.6) and the signal_meta flag.
 */

/** Delta flag bit gating a trailing signal_meta section. */
private const val FLAG_NODE_HAS_SIGNAL_DEPS: UByte = 0x40u

/** Decodes a Delta (patch) frame (Appendix D §D.1 + §D.2). */
internal fun FrameDeserializer.decodeDelta(
    r: ByteReader,
    version: UByte,
): FluxFrame {
    val seq = r.u32().toUInt()
    val flags = r.u8()
    val patchCount = r.count("delta.patch_count")
    val handlerCount = r.count("delta.handler_count")
    val strCount = r.count("delta.string_count")
    val patches = ArrayList<Patch>(patchCount)
    repeat(patchCount) { patches.add(decodePatch(r)) }
    val strings = ArrayList<StringEntry>(strCount)
    repeat(strCount) { strings.add(decodeStringEntry(r)) }
    val (blob, handlers) = decodeHandlerSection(r, version)
    // Validate handlerCount (T-316.6): the D.1 header count must match the
    // HandlerDef count decoded from the D.12 handler section.
    if (handlers.size != handlerCount) {
        throw WireError(
            "handler_count mismatch: header=%d decoded=%d".format(handlerCount, handlers.size)
        )
    }
    var signalMeta = emptyMap<UInt, NodeSignalMeta>()
    if ((flags and FLAG_NODE_HAS_SIGNAL_DEPS.toInt()) != 0) {
        signalMeta = decodeSignalMetaSection(r, version)
    }
    return FluxFrame(
        version = version,
        seq = seq,
        fullTree = false,
        patches = patches,
        root = null,
        strings = strings,
        stateDelta = emptyList(),
        handlers = handlers,
        bytecodeBlob = blob,
        extraNodes = emptyList(),
        signalMeta = signalMeta,
    )
}
