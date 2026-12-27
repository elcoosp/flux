package dev.flux.host.wire

/**
 * Value-section decoding for [FrameDeserializer] (FLUX-088 split): the §D.5
 * `WireValue` tags, the §D.9 string-table entries, and the ADR-0027 (FA-IRWIRE)
 * signal_meta section (§T13). These are the shared leaf readers the frame-type
 * modules (`FrameDeserializerInit` / `FrameDeserializerDelta` /
 * `FrameDeserializerError`) and the patch/tree modules
 * (`FrameDeserializerPatch` / `FrameDeserializerNode`) build on.
 */

/** Decodes one §D.5 `WireValue` (tag byte + payload); recursion covers lists/records. */
internal fun FrameDeserializer.decodeValue(r: ByteReader): WireValue =
    when (val tag = r.u8()) {
        0x00 -> WireValue.Null
        0x01 -> WireValue.IntVal(r.i64())
        0x02 -> WireValue.FloatVal(r.f64())
        0x03 -> WireValue.BoolVal(r.u8() != 0)
        0x04 -> WireValue.StrVal(r.u32().toUInt())
        0x05 -> WireValue.HandlerRefVal(r.u32().toUInt())
        0x06 -> {
            val count = r.count("value.list.count")
            val items = ArrayList<WireValue>(count)
            repeat(count) { items.add(decodeValue(r)) }
            WireValue.ListVal(items)
        }
        0x07 -> {
            val count = r.count("value.record.count")
            val fields = ArrayList<WireValue.RecordVal.Field>(count)
            repeat(count) {
                val idx = r.u16().toUShort()
                fields.add(WireValue.RecordVal.Field(idx, decodeValue(r)))
            }
            WireValue.RecordVal(fields)
        }
        else -> throw WireError("unknown value tag $tag at offset ${r.position}")
    }

/** Decodes one §D.9 string-table entry: a u32 string id + count-prefixed UTF-8 text. */
internal fun FrameDeserializer.decodeStringEntry(r: ByteReader): StringEntry {
    val id = r.u32().toUInt()
    val len = r.count("string.len")
    val text = r.utf8(len)
    return StringEntry(id, text)
}

/** Decodes the ADR-0027 (FA-IRWIRE) signal_meta section (Appendix D §T13). */
internal fun FrameDeserializer.decodeSignalMetaSection(r: ByteReader, version: UByte): Map<UInt, NodeSignalMeta> {
    val count = r.u16()
    val out = LinkedHashMap<UInt, NodeSignalMeta>(count)
    repeat(count) {
        val nodeId = r.u32().toUInt()
        val depCount = r.u16()
        val deps = ArrayList<UInt>(depCount)
        repeat(depCount) { deps.add(r.u32().toUInt()) }
        val thunkPresent = r.u8()
        val thunk: ClosureRef? = if (thunkPresent != 0) decodeClosureRef(r) else null
        val layoutCount = r.u16()
        val layout = ArrayList<UShort>(layoutCount)
        repeat(layoutCount) { layout.add(r.u16().toUShort()) }
        // FLUX-072 / ADR-0050: trailing per-ForEach `item_slot` (u8 present + u32 id).
        val itemSlotPresent = r.u8()
        val itemSlot: UInt? = if (itemSlotPresent != 0) r.u32().toUInt() else null
        out[nodeId] = NodeSignalMeta(deps, thunk, layout, itemSlot)
    }
    return out
}
