package dev.flux.host.wire

/**
 * Patch-stream decoding for [FrameDeserializer] (FLUX-088 split): the §D.2
 * patch tags (`Replace`/`Update`/`Insert`/`Remove`/`Reorder`/`Handler`/
 * `Reattach`) and their per-tag payloads, plus the `PropDiff` body the
 * `Update` tag carries.
 */

/** Decodes one §D.2 patch (tag byte + tag-specific payload) from the delta patch stream. */
internal fun FrameDeserializer.decodePatch(r: ByteReader): Patch {
    val tag = r.u8().toUByte()
    return when (tag.toInt()) {
        0x01 -> decodeReplacePatch(r, tag)
        0x02 -> decodeUpdatePatch(r, tag)
        0x03 -> decodeInsertPatch(r, tag)
        0x04 -> decodeRemovePatch(r, tag)
        0x05 -> decodeReorderPatch(r, tag)
        0x06 -> decodeHandlerPatch(r, tag)
        0x07 -> decodeReattachPatch(r, tag)
        else -> throw WireError("unknown patch tag ${tag.toInt()} at offset ${r.position}")
    }
}

/** `Replace` payload: u32 id, Node. */
private fun FrameDeserializer.decodeReplacePatch(r: ByteReader, tag: UByte): Patch =
    Patch( // Replace: u32 id, Node
        tag,
        id = r.u32().toUInt(),
        parentId = 0u,
        index = 0u,
        node = decodeNode(r),
        diff = null,
        keyCount = 0u,
        keys = emptyList(),
        closure = null,
    )

/** `Update` payload: u32 id, PropDiff. */
private fun FrameDeserializer.decodeUpdatePatch(r: ByteReader, tag: UByte): Patch {
    val id = r.u32().toUInt()
    return Patch(
        tag,
        id = id,
        parentId = 0u,
        index = 0u,
        node = null,
        diff = decodePropDiff(r),
        keyCount = 0u,
        keys = emptyList(),
        closure = null,
    )
}

/** `Insert` payload: u32 parent_id, u16 index, Node. */
private fun FrameDeserializer.decodeInsertPatch(r: ByteReader, tag: UByte): Patch {
    val parent = r.u32().toUInt()
    val index = r.u16().toUShort()
    return Patch(
        tag,
        id = 0u,
        parentId = parent,
        index = index,
        node = decodeNode(r),
        diff = null,
        keyCount = 0u,
        keys = emptyList(),
        closure = null,
    )
}

/** `Remove` payload: u32 id. */
private fun FrameDeserializer.decodeRemovePatch(r: ByteReader, tag: UByte): Patch =
    Patch( // Remove: u32 id
        tag,
        id = r.u32().toUInt(),
        parentId = 0u,
        index = 0u,
        node = null,
        diff = null,
        keyCount = 0u,
        keys = emptyList(),
        closure = null,
    )

/** `Reorder` payload: u32 parent_id, count key_count, [u32; key_count]. */
private fun FrameDeserializer.decodeReorderPatch(r: ByteReader, tag: UByte): Patch {
    val parent = r.u32().toUInt()
    val keyCount = r.count("patch.reorder.keys")
    val keys = ArrayList<UInt>(keyCount)
    repeat(keyCount) { keys.add(r.u32().toUInt()) }
    return Patch(
        tag,
        id = 0u,
        parentId = parent,
        index = 0u,
        node = null,
        diff = null,
        keyCount = keyCount.toUInt(),
        keys = keys,
        closure = null,
    )
}

/** `Handler` payload: u32 id, ClosureRef. */
private fun FrameDeserializer.decodeHandlerPatch(r: ByteReader, tag: UByte): Patch {
    val id = r.u32().toUInt()
    return Patch(
        tag,
        id = id,
        parentId = 0u,
        index = 0u,
        node = null,
        diff = null,
        keyCount = 0u,
        keys = emptyList(),
        closure = decodeClosureRef(r),
    )
}

/** `Reattach` payload: u32 old_id, u32 new_id, Node (the ADR-0027 state-preserving re-key). */
private fun FrameDeserializer.decodeReattachPatch(r: ByteReader, tag: UByte): Patch {
    val old = r.u32().toUInt()
    val new = r.u32().toUInt()
    return Patch(
        tag,
        id = new,
        parentId = 0u,
        index = 0u,
        node = decodeNode(r),
        diff = null,
        keyCount = 0u,
        keys = emptyList(),
        closure = null,
        oldId = old,
        newId = new,
    )
}

/** Decodes a §D.2 `PropDiff`: count-prefixed (index, value) changes + removals. */
internal fun FrameDeserializer.decodePropDiff(r: ByteReader): PropDiff {
    val changeCount = r.count("propdiff.change_count")
    val changes = ArrayList<Pair<UShort, WireValue>>(changeCount)
    repeat(changeCount) {
        val idx = r.u16().toUShort()
        changes.add(idx to decodeValue(r))
    }
    val removalCount = r.count("propdiff.removal_count")
    val removals = ArrayList<UShort>(removalCount)
    repeat(removalCount) { removals.add(r.u16().toUShort()) }
    return PropDiff(changes, removals)
}
