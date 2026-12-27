package dev.flux.host.wire

/**
 * Init (full-tree) frame decoding for [FrameDeserializer] (FLUX-088 split):
 * Appendix D §D.12.2 — the root tree, flat extra nodes, the signal state
 * seed, the source map, the literal string table, the separate component-name
 * interning table, the handler (closure) section and the optional ADR-0027
 * signal_meta presence marker.
 */

/** Decodes an Init (full-tree) frame (Appendix D §D.12.2). */
internal fun FrameDeserializer.decodeInit(
    r: ByteReader,
    version: UByte,
): FluxFrame {
    val seq = r.u32().toUInt()
    val root = decodeNode(r)
    val extraNodes = decodeInitExtraNodes(r)
    val stateDelta = decodeInitStateSeed(r)
    decodeInitSourceMap(r)
    val strings = decodeInitStringTable(r)
    val componentNames = decodeInitComponentNames(r)
    // Handler (closure) section (Appendix D §D.12, Gap G1): always present
    // as a self-describing blob + HandlerDef stream.
    val (blob, handlers) = decodeHandlerSection(r, version)
    // ADR-0027 (FA-IRWIRE): optional signal_meta section, gated by a 1-byte
    // presence marker (a `0` marker means no dynamic nodes this frame).
    var signalMeta = emptyMap<UInt, NodeSignalMeta>()
    if (r.has(1)) {
        val marker = r.u8()
        if (marker != 0) signalMeta = decodeSignalMetaSection(r, version)
    }
    return FluxFrame(
        version = version,
        seq = seq,
        fullTree = true,
        patches = emptyList(),
        root = root,
        strings = strings,
        componentNames = componentNames,
        stateDelta = stateDelta,
        handlers = handlers,
        bytecodeBlob = blob,
        extraNodes = extraNodes,
        signalMeta = signalMeta,
    )
}

/**
 * The flat descendant list: Appendix D §D.12.2 — the full tree is root
 * followed by a u32 count of descendant nodes.
 */
private fun FrameDeserializer.decodeInitExtraNodes(r: ByteReader): List<WireNode> {
    val extraCount = r.u32().toUInt()
    val extraNodes = ArrayList<WireNode>(extraCount.toInt())
    repeat(extraCount.toInt()) { extraNodes.add(decodeNode(r)) }
    return extraNodes
}

/** The signal state seed: count of (u32 signalId, §D.5 value) pairs. */
private fun FrameDeserializer.decodeInitStateSeed(r: ByteReader): List<Pair<UInt, WireValue>> {
    val seedCount = r.count("init.seed")
    val stateDelta = ArrayList<Pair<UInt, WireValue>>(seedCount)
    repeat(seedCount) {
        val id = r.u32().toUInt()
        stateDelta.add(id to decodeValue(r))
    }
    return stateDelta
}

/** The source map: count of (u32 fileId, count + utf8 path); the path is consumed, not modeled. */
private fun FrameDeserializer.decodeInitSourceMap(r: ByteReader) {
    val smCount = r.count("init.srcmap")
    repeat(smCount) {
        r.u32() // fileId
        val len = r.count("init.srcmap.path.len")
        r.utf8(len) // path (consumed; not modeled on the Android FluxFrame)
    }
}

/**
 * The literal string table: string_count is a u32 (Appendix D §D.12.2). These
 * are LITERAL strings only (text props, etc.); component-name interning lives
 * in its own section below so the two id spaces never collide on the wire.
 */
private fun FrameDeserializer.decodeInitStringTable(r: ByteReader): List<StringEntry> {
    val strCount = r.u32().toUInt()
    val strings = ArrayList<StringEntry>(strCount.toInt())
    repeat(strCount.toInt()) { strings.add(decodeStringEntry(r)) }
    return strings
}

/**
 * Appendix D §D.9: component-name interning, a SEPARATE count then
 * `(u32 ComponentId, utf8 name)` pairs. These bind each node's
 * `componentId` to its adapter name ("Text", "Column", ...). They are
 * NOT string literals and MUST NOT be fed to the string resolver; the
 * registry consumes them via `componentNames`.
 */
private fun FrameDeserializer.decodeInitComponentNames(r: ByteReader): List<StringEntry> {
    val componentCount = r.count("init.component_names.count")
    val componentNames = ArrayList<StringEntry>(componentCount)
    repeat(componentCount) {
        val cid = r.u32().toUInt()
        val nameLen = r.count("init.component_names.name_len")
        val name = r.utf8(nameLen)
        componentNames.add(StringEntry(cid, name))
    }
    return componentNames
}
