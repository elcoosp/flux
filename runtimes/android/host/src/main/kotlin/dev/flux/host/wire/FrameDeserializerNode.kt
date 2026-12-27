package dev.flux.host.wire

/**
 * Node-tree decoding for [FrameDeserializer] (FLUX-088 split): the §D.3
 * `WireNode` wire format (props, children, handler refs, span, the `@pure`
 * kind-bit) and the §D.3 child tags (node reference / ForEach splice).
 */

/**
 * Decodes one §D.3 `WireNode`: id, kind byte, component id, props, children,
 * handler ids, source span.
 */
internal fun FrameDeserializer.decodeNode(r: ByteReader): WireNode {
    val id = r.u32().toUInt()
    val kindByte = r.u8()
    // Bit 0x20 of the kind byte carries the `@pure` flag (Appendix D §D.4);
    // the low bits are the wire NodeKind tag.
    val isPure = (kindByte and 0x20) != 0
    // The wire kind byte is the NodeKind enum (0 = component, 1 = primitive);
    // we keep it only as a fallback tag. Real resolution is by `componentId`
    // against the synced string table (see AdapterRegistry / ShadowTree),
    // which maps the id to the component name ("Text", "Column", ...).
    val kind = (kindByte and 0x1F).toString()
    val componentId = r.u32().toUInt()
    val propCount = r.count("node.props.count")
    val props = decodeNodeProps(r, propCount)
    val childCount = r.count("node.child_count")
    val children = ArrayList<WireChild>(childCount)
    repeat(childCount) { children.add(decodeChild(r)) }
    val handlerCount = r.count("node.handler_count")
    val handlerIds = ArrayList<UInt>(handlerCount)
    repeat(handlerCount) { handlerIds.add(r.u32().toUInt()) }
    val spanFile = r.u32().toUInt()
    val spanStart = r.u32().toUInt()
    val spanEnd = r.u32().toUInt()
    return WireNode(id, kind, componentId, props, children, handlerIds, isPure, spanFile, spanStart, spanEnd)
}

/** Reads one node's prop list: count-prefixed (u16 prop index, §D.5 value) pairs. */
private fun FrameDeserializer.decodeNodeProps(
    r: ByteReader,
    propCount: Int,
): ArrayList<Pair<UShort, WireValue>> {
    val props = ArrayList<Pair<UShort, WireValue>>(propCount)
    repeat(propCount) {
        val idx = r.u16().toUShort()
        props.add(idx to decodeValue(r))
    }
    return props
}

/** Decodes one §D.3 child tag: a node reference (0x01) or a ForEach splice (0x02). */
internal fun FrameDeserializer.decodeChild(r: ByteReader): WireChild =
    when (val tag = r.u8()) {
        0x01 -> WireChild.Node(r.u32().toUInt())
        0x02 -> WireChild.Splice(decodeSpliceItems(r))
        else -> throw WireError("unknown child tag $tag at offset ${r.position}")
    }

/** Reads one splice's count-prefixed (u64 key, node id) items. */
private fun decodeSpliceItems(r: ByteReader): List<Pair<ULong, UInt>> {
    val itemCount = r.count("child.splice.count")
    val items = ArrayList<Pair<ULong, UInt>>(itemCount)
    repeat(itemCount) {
        val key = r.u32().toULong() // u64 key (low 32 read)
        r.u32() // high 32 of key (disjoint in MLP host: key is u32)
        items.add(key to r.u32().toUInt())
    }
    return items
}
