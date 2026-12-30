package dev.flux.host.wire

/**
 * Binary frame parser for the Flux wire protocol (Appendix D).
 *
 * Decodes the shared `FLUX` header (§D.1), the node tree (§D.3), values (§D.5),
 * patches (§D.2), string entries (§D.9), and state delta (§D.10). The result is
 * an immutable [FluxFrame] that the runtime applies to the [dev.flux.host.shadow.ShadowTree].
 *
 * Decoding is total: a malformed buffer raises [WireError] rather than
 * producing a half-built tree, so the host can show a red error overlay instead
 * of crashing (Appendix E §E.6).
 *
 * The 6-byte header is magic(4) | version(1) | kind(1); the remaining layout
 * depends on kind (Appendix D §D.1):
 * - FRAME_INIT (0x02): seq, root, a u32 count of extraNodes, the signal
 *   state_seed, the source_map, the string_count (u32) + string table, then the
 *   handler (closure) section.
 * - FRAME_DELTA (0x04): seq, flags, patch_count, handler_count, string_count
 *   (all u16), then the patch stream, the string delta, the handler section.
 *
 * The per-frame-type readers live in single-responsibility sibling modules
 * (FLUX-088 split, mirroring the Rust `frame/` split): Init
 * (`FrameDeserializerInit`), Delta (`FrameDeserializerDelta`), Error +
 * housekeeping frames (`FrameDeserializerError`), with the shared leaf readers
 * in `FrameDeserializerPatch` / `FrameDeserializerHandler` /
 * `FrameDeserializerNode` / `FrameDeserializerValue`. This object keeps the
 * protocol constants and the kind dispatch.
 */
public object FrameDeserializer {
    /** Little-endian magic FLUX (Appendix D §D.1). */
    public const val MAGIC: UInt = 0x465C5558u

    /** The `Server → Host` DevTools command frame kind (`0x11`, ADR-0039 /
     * FLUX-062), routed through [deserializeDebugCommand] instead of the
     * tree-frame `deserialize` dispatch. */
    public const val FRAME_DEBUG_COMMAND: UByte = 0x11u

    /** The wire protocol version this host implements. A frame whose version
     * byte differs is rejected fail-closed (FLUX-050 / ADR-0056): an old host
     * must never silently mis-decode a newer server's frames, and a new host
     * must never accept an older server's incompatible layout. The mismatch
     * surfaces as a red banner, never a crash. */
    public const val PROTOCOL_VERSION: UByte = 0x03u

    /** The oldest wire version this host can still decode. The Rust encoder
     * always writes [PROTOCOL_VERSION] (v3), but hosts accept the preceding
     * version too via the [ByteReader.count] dispatch, so a v3 dev server can
     * serve a v2-built host during the transition and a v2 server can still
     * drive a v3 host (ADR-0059 §"Migration and compatibility"). */
    public const val PROTOCOL_VERSION_MIN: UByte = 0x02u

    /** Protocol versions this host can decode. ADR-0059 widened 16 length
     * prefixes from u16 to u32 in v3; v2 is retained for the decoder's
     * fallback path (the `FrameBuilder` test helper and the committed
     * v2 wire fixtures exercise it). Any other version is rejected
     * fail-closed (FLUX-050 / ADR-0056). `internal` so the per-kind
     * sibling modules validate their own raw-byte entry points too
     * (`FrameDeserializerDebug`). */
    internal val SUPPORTED_VERSIONS: Set<UByte> = setOf(0x02u, 0x03u)

    /** FluxFrame kind constants mirroring crates/flux-ir-serde/src/frame.rs. */
    private const val FRAME_INIT: UByte = 0x02u
    private const val FRAME_DELTA: UByte = 0x04u
    private const val FRAME_ERROR: UByte = 0x03u
    private const val FRAME_HEARTBEAT: UByte = 0x05u
    private const val FRAME_INTERN_STRING: UByte = 0x07u
    private const val FRAME_STRING_INTERNED: UByte = 0x08u

    /** Decodes [bytes] into a [FluxFrame], or raises [WireError] on a malformed frame. */
    public fun deserialize(bytes: ByteArray): FluxFrame {
        val r = ByteReader(bytes)
        val magic = r.u32().toUInt()
        if (magic != MAGIC) {
            throw WireError("bad magic 0x%08X (expected 0x%08X)".format(magic.toLong(), MAGIC.toLong()))
        }
        val version = r.u8().toUByte()
        if (version !in SUPPORTED_VERSIONS) {
            // Fail-closed handshake (FLUX-050 / ADR-0056): refuse to decode a
            // frame whose protocol version the host does not implement. An old
            // host + new server (or vice-versa) must surface an actionable red
            // banner, not a silent mis-decode / crash.
            throw WireError(
                String.format("protocol version 0x%02X not supported by host (expected 0x%02X); update the host or the dev server", version.toInt(), PROTOCOL_VERSION.toInt())
            )
        }
        r.setVersion(version)
        val kind = r.u8().toUByte()
        return when (kind) {
            FRAME_INIT -> decodeInit(r, version)
            FRAME_DELTA -> decodeDelta(r, version)
            FRAME_ERROR -> decodeError(r, version)
            FRAME_HEARTBEAT, FRAME_INTERN_STRING, FRAME_STRING_INTERNED ->
                controlFrame(version, kind)
            else -> throw WireError("unknown frame kind 0x%02X".format(kind.toInt()))
        }
    }
}
