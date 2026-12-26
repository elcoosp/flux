package dev.flux.host.shadow

/**
 * ForEach derived-id derivation for [ShadowTree] (FLUX-088 split): the D1/D2
 * normative FNV-1a-32 streams shared by every platform (Rust oracle
 * `derive_foreach_row_id`/`derive_foreach_child_id`, iOS `deriveForEachRowId`).
 * These are pure functions of their arguments — they touch no tree state —
 * but stay extensions of [ShadowTree] because the executors and the golden
 * tests consume them through the tree's public surface.
 */

/**
 * FNV-1a-32 over a byte slice (D1/D2 normative algorithm; the single shared
 * helper per P2.36 — both row-id and child-id derivation go through here).
 */
internal fun ShadowTree.fnv1a(bytes: ByteArray): UInt {
    var h: UInt = 0x811c9dc5u
    for (b in bytes) {
        h = h xor (b.toUInt() and 0xFFu)
        h = h * 0x01000193u
    }
    return h
}

/**
 * Derives the row id from the ForEach [foreachId] and either the splice
 * [key] (when present, a u64 from the wire splice items) or the [rowIndex].
 *
 * Algorithm: `fnv1a(foreachId LE || 0x2C || seed LE) | 0x8000_0000`.
 * The 0x2C marker byte separates the ForEach id from the row seed so the
 * same index under different ForEach nodes diverges (D1). The 0x80 marker
 * bit guarantees the id is ≥ 0x8000_0000, never colliding with a real server
 * node id (D2).
 */
internal fun ShadowTree.deriveForEachRowId(
    foreachId: UInt,
    seed: ULong,
): UInt {
    val bytes = ByteArray(4 + 1 + 8)
    // foreachId as u32 LE (4 bytes)
    var i = 0
    var v = foreachId
    for (j in 0..3) {
        bytes[i++] = (v and 0xFFu).toByte()
        v = v shr 8
    }
    bytes[i++] = 0x2C // marker byte
    // seed as u64 LE (8 bytes)
    var sv = seed
    for (j in 0..7) {
        bytes[i++] = (sv and 0xFFu).toByte()
        sv = sv shr 8
    }
    return fnv1a(bytes) or 0x80000000u
}

/**
 * Derives a child id for a child of expanded ForEach row [rowId], from the
 * original template/child [origId].
 *
 * Algorithm: `fnv1a(row_id LE || 0x3F || orig_id LE) | 0xC000_0000`.
 * The 0x3F separator and 0xC0 marker pair distinguish child ids from row
 * ids (0x80…) so both live in the derived-id space without collision (D2).
 */
internal fun ShadowTree.deriveForEachChildId(
    rowId: UInt,
    origId: UInt,
): UInt {
    val bytes = ByteArray(8 + 1 + 8)
    var i = 0
    var rv = rowId.toULong()
    for (j in 0..7) {
        bytes[i++] = (rv and 0xFFu).toByte()
        rv = rv shr 8
    }
    bytes[i++] = 0x3F // marker byte
    var ov = origId.toULong()
    for (j in 0..7) {
        bytes[i++] = (ov and 0xFFu).toByte()
        ov = ov shr 8
    }
    return fnv1a(bytes) or 0xC0000000u
}

/**
 * Derives a child id for a *keyed* `WireChild.Splice` item of an expanded
 * ForEach row — uses the splice `key` (u64) instead of the template's
 * `origId`. Same FNV-1a stream + 0x3F + 0xC000_0000 marker as
 * [deriveForEachChildId], but keyed by the wire splice key so keyed
 * children keep a stable, edit-immune identity (T-331 / D10).
 */
internal fun ShadowTree.deriveForEachKeyChild(
    rowId: UInt,
    key: ULong,
): UInt {
    val bytes = ByteArray(8 + 1 + 8)
    var i = 0
    var rv = rowId.toULong()
    for (j in 0..7) {
        bytes[i++] = (rv and 0xFFu).toByte()
        rv = rv shr 8
    }
    bytes[i++] = 0x3F // marker byte
    var kv = key
    for (j in 0..7) {
        bytes[i++] = (kv and 0xFFu).toByte()
        kv = kv shr 8
    }
    return fnv1a(bytes) or 0xC0000000u
}
