//  FrameDeserializer.swift
//  Decodes Flux wire frames (Appendix D) into `FluxFrame`.
//
//  The decoder is a behavioral mirror of the Rust dev-server serializer: same
//  magic, same little-endian layout, same implicit `string_id -> FluxValue.str`
//  rule for `Str` values (Appendix D §D.5). A corrupt or truncated frame raises
//  `WireError` with the failing byte offset rather than panicking.
//
//  Split into single-responsibility modules (FLUX-088 slice 42): this file
//  carries the frame-kind constants, the kind-dispatch entry point (`decode`)
//  and the control-frame builder; the per-frame-type and per-section readers
//  live in `FrameDeserializer{Value,Node,Patch,Handler,Strings,Init,Delta,
//  Error}.swift` extensions.

/// Frame kind and flag constants mirroring the Rust wire protocol
/// (`crates/flux-ir-serde/src/frame.rs`, Appendix D §D.1).
enum FrameKind {
    /// `Init` (full-tree) frame type byte.
    static let initByte: UInt8 = 0x02
    /// `Delta` (patch) frame type byte.
    static let deltaByte: UInt8 = 0x04
    /// `Delta` flag bit indicating a trailing `signal_meta` section.
    static let flagNodeHasSignalDeps: UInt8 = 0x40
    /// `Error` frame type byte (Appendix D §D.12.3).
    static let errorByte: UInt8 = 0x03
    /// `Heartbeat` frame type byte (Appendix D §D.12.5).
    static let heartbeatByte: UInt8 = 0x05
    /// `InternString` request frame type byte (Appendix D §D.12.6, Host → Server).
    static let internStringByte: UInt8 = 0x07
    /// `StringInterned` response frame type byte (Appendix D §D.12.7, Server → Host).
    static let stringInternedByte: UInt8 = 0x08
    /// `DebugCommand` frame type byte (Appendix D §D.12, ADR-0039 / FLUX-062,
    /// Server → Host): decoded through `decodeDebugCommand`, never the tree
    /// frame `decode` dispatch.
    static let debugCommandByte: UInt8 = 0x11
}

/// Decodes Flux binary frames (Appendix D) into host-side `FluxFrame` models.
enum FrameDeserializer {
    /// The 4-byte frame magic: `0x465C5558` (FLUX in little-endian).
    static let magic: UInt32 = 0x465C_5558

    /// The wire protocol version this host implements. A frame whose version
    /// byte differs is rejected fail-closed (FLUX-050 / ADR-0056): an old host
    /// must never silently mis-decode a newer server's frames, and a new host
    /// must never accept an older server's incompatible layout. The mismatch
    /// surfaces as a red banner, never a crash.
    static let protocolVersion: UInt8 = 0x03

    /// The oldest wire version this host can still decode. The Rust encoder
    /// always writes `PROTOCOL_VERSION` (v3), but hosts accept the preceding
    /// version too via the `ByteReader::count` dispatch, so a v3 dev server
    /// can serve a v2-built host during the transition and a v2 server can
    /// still drive a v3 host (ADR-0059 §"Migration and compatibility").
    static let protocolVersionMin: UInt8 = 0x02

    /// Decodes a frame from raw bytes.
    ///
    /// The 6-byte header is `magic(4) | version(1) | kind(1)`; the remaining
    /// layout depends on `kind` (Appendix D §D.1):
    /// - `FRAME_INIT` (0x02): `seq`, `root`, a `u32` count of `extraNodes`
    ///   (the remaining descendants, flat), the signal `state_seed`, the
    ///   `source_map`, the `string_count` (u32) + string table, the handler
    ///   (closure) section, and an optional `signal_meta` marker.
    /// - `FRAME_DELTA` (0x04): `seq`, `flags`, `patch_count`, `handler_count`,
    ///   `string_count` (all u16), then the patch stream, the string delta, the
    ///   handler section, and an optional `signal_meta` (gated by
    ///   `FLAG_NODE_HAS_SIGNAL_DEPS` in `flags`).
    ///
    /// Every node in an Init frame — root and extras — is registered in `nodes`
    /// so the reconciler resolves child ids without a second round-trip.
    /// - Throws: `WireError` on malformed input, or a caller-supplied error from
    ///   the value/closure decoders.
    static func decode(_ bytes: [UInt8]) throws -> FluxFrame {
        var r = ByteReader(bytes)
        let rawMagic = try r.u32()
        guard rawMagic == magic else {
            throw WireError.badMagic(offset: 0, value: rawMagic)
        }
        let version = try r.u8()
        guard version >= Self.protocolVersionMin && version <= Self.protocolVersion else {
            // Fail-closed handshake (FLUX-050 / ADR-0056): refuse to decode a
            // frame whose protocol version the host does not implement. An old
            // host + new server (or vice-versa) must surface an actionable red
            // banner, not a silent mis-decode / crash. ADR-0059 widens the
            // accepted range to [2, 3]: v2 is still readable via the
            // `ByteReader::count` version dispatch, so a v2 server can drive
            // a v3 host during the transition.
            throw WireError.unsupportedVersion(offset: 5, actual: version, expected: Self.protocolVersion)
        }
        r.setVersion(version)
        let kind = try r.u8()
        switch kind {
        case FrameKind.initByte:
            return try decodeInit(&r, version: version)
        case FrameKind.deltaByte:
            return try decodeDelta(&r, version: version)
        case FrameKind.errorByte:
            return try decodeError(&r, version: version)
        case FrameKind.heartbeatByte, FrameKind.internStringByte, FrameKind.stringInternedByte:
            // Housekeeping frames: no tree mutation, no reconciler action.
            return controlFrame(version: version, kind: kind)
        default:
            throw WireError.unknownTag(offset: 5, tag: kind)
        }
    }

    /// Builds a no-tree-data housekeeping frame (`Heartbeat`/`InternString`/
    /// `StringInterned`).
    private static func controlFrame(version: UInt8, kind: UInt8) -> FluxFrame {
        FluxFrame(
            version: version,
            seq: 0,
            flags: kind,
            root: nil,
            nodes: [:],
            patches: [],
            handlers: [],
            strings: [],
            state: [],
            files: [],
            componentNames: [],
            signalMeta: [:],
            error: nil,
            isControl: true
        )
    }

}
