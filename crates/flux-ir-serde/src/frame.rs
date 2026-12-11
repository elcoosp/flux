//! Wire frame construction and header codec (Appendix D §D.1, §D.12).
//!
//! The frame family uses two header shapes:
//! - **Delta** frames follow the generic D.1 header: `magic(4) version(1)
//!   frame_type(1)=0x04 seq(4) flags(1) patch_count(2) handler_count(2)
//!   string_count(2)`, payload at offset 16.
//! - **Hello / Init / Error / Heartbeat** follow the D.12 handshake layout:
//!   `magic(4) version(1) frame_type(1)` then a type-specific payload
//!   (Hello has no sequence number; Init/Error carry `seq` at offset 6).
//!
//! All integers are little-endian. Production decoders in Swift/Kotlin (FLUX-007,
//! FLUX-008) read the same byte layout.
//!
//! **Handler transport (Gap G1):** `Init` and `Delta` frames optionally carry a
//! handler section — a shared `bytecode` blob plus a `HandlerDef` stream (D.8)
//! whose `ClosureRef`s index that blob by offset/length. This is the wire bridge
//! the dev server needs to ship handler bodies; before it, closures had no
//! transport.

use crate::wire::{
    MAX_FRAME_BYTES, NodeSignalMeta, Reader, WireError, Writer, decode_bytecode_blob,
    decode_handler_def, decode_node, decode_patch, decode_signal_meta_section, decode_string_entry,
    decode_value, encode_bytecode_blob, encode_handler_def, encode_node, encode_patch,
    encode_signal_meta_section, encode_string_entry, encode_value, validate_bytecode,
};
use flux_ir::ClosureIR;
use flux_syntax::{
    ComponentId, FileId, HandlerId, NodeRef, Patch, SignalId, SourceExcerpt, Span, StringId,
    StringTable, Value,
};

/// Magic bytes `"FLUX"` in little-endian (`0x465C5558`).
pub const MAGIC: u32 = 0x465C_5558;
/// Current wire protocol version.
///
/// Bumped 1 → 2 for the ADR-0057 `SourceExcerpt` field (carried on `ClosureRef`
/// and the `Error` frame). v2 frames are not byte-compatible with v1 decoders,
/// so an old host must fail closed (FLUX-050 / ADR-0056) rather than mis-decode.
/// All three decoders (Rust round-trip, iOS, Android) are updated in lockstep in
/// FLUX-075; no v1 host ships to users.
pub const PROTOCOL_VERSION: u8 = 3;

/// Minimum protocol version this binary can still decode.
///
/// ADR-0059: v3 bumped the wire schema — the 16 user-authored collection
/// prefixes moved from `u16` to `u32` (Appendix D §D.1–§D.12). The decoder
/// dispatches on the version byte in the header: v3 uses the wider layout,
/// v2 reads the narrower form and widens. Anything outside
/// `[PROTOCOL_VERSION_MIN, PROTOCOL_VERSION]` fails closed with
/// `WireError::InvalidTag`.
pub const PROTOCOL_VERSION_MIN: u8 = 2;

/// `frame_type` byte at header offset 5 (Appendix D §D.12).
pub const FRAME_HELLO: u8 = 0x01;
/// `frame_type` for the `Init` (full-tree) frame.
pub const FRAME_INIT: u8 = 0x02;
/// `frame_type` for the `Error` frame.
pub const FRAME_ERROR: u8 = 0x03;
/// `frame_type` for the `Delta` (patch) frame (D.1).
pub const FRAME_DELTA: u8 = 0x04;
/// `frame_type` for the `Heartbeat` frame (D.12.5).
pub const FRAME_HEARTBEAT: u8 = 0x05;
/// `frame_type` for the `InternString` request (Host → Server, brittleness 4a).
pub const FRAME_INTERN_STRING: u8 = 0x07;
/// `frame_type` for the `StringInterned` response (Server → Host, 4a).
pub const FRAME_STRING_INTERNED: u8 = 0x08;

/// Bit ceiling for canonical string ids.
///
/// Ids below `STRING_ID_CANONICAL_CEILING` are assigned by the server's string
/// table (Appendix D §D.9) and are stable across edits. Ids at or above this
/// bit are reserved for host-side synthetic fallbacks — the runtime must never
/// emit one from the wire path, since doing so silently bypasses interning and
/// reintroduces the brittleness 4a was raised to remove. The Kotlin/Android
/// `StringResolver` and Swift `FluxBytecodeVM` both OR this mask onto a hash
/// only as a last-resort fallback, which `InternString`/`StringInterned` retire.
pub const STRING_ID_CANONICAL_CEILING: u32 = 0x8000_0000;

/// Bit flags inside a `Delta` frame's `flags` byte (D.1).
///
/// These name the reserved `flags` bits; the devserver sets/reads them when it
/// ships `StateDelta`/`SourceMapDelta`/string-delta sections (D.10–D.11). The
/// Delta encoder here leaves `flags` at 0 by default, so the constants are not
/// yet referenced in-tree — kept as the normative bit map.
#[allow(dead_code)]
pub const FLAG_FULL_TREE: u8 = 1 << 0;
/// Error frame flag.
#[allow(dead_code)]
pub const FLAG_ERROR: u8 = 1 << 1;
/// Heartbeat flag.
#[allow(dead_code)]
pub const FLAG_HEARTBEAT: u8 = 1 << 2;
/// Carries a `StateDelta` after the strings.
#[allow(dead_code)]
pub const FLAG_HAS_STATE_DELTA: u8 = 1 << 3;
/// Carries a `SourceMapDelta` after the state delta.
#[allow(dead_code)]
pub const FLAG_HAS_SRC_MAP_DELTA: u8 = 1 << 4;
/// Carries a `StringEntry` delta (otherwise `string_count` is 0).
#[allow(dead_code)]
pub const FLAG_HAS_STRING_DELTA: u8 = 1 << 5;
/// **ADR-0027 (FA-IRWIRE):** carries a `signal_meta` section — the per-node
/// `signal_deps` / `prop_thunk` / `prop_layout` metadata (T13/T14).
///
/// **Bit assignment is provisional** — reserved here pending Appendix D
/// ratification by the wire-spec owner. Do not assume this exact bit in the
/// production host decoders. See `docs/spawn/fresh/FA-IRWIRE-signal-deps-thunks.md`
/// (OQ-2) and flag the chosen index (`1 << 6`, the first free bit after the
/// D.1 layout's `1<<5`) to the orchestrator for ratification.
#[allow(dead_code)]
pub const FLAG_NODE_HAS_SIGNAL_DEPS: u8 = 1 << 6;

/// The kind of a wire frame, derived from the `frame_type` byte (Appendix D §D.12).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameKind {
    /// Handshake frame (Host → Server, Appendix D §D.12.1).
    Hello,
    /// Full-tree `Init` frame (Appendix D §D.12.2).
    Init,
    /// Error frame.
    Error,
    /// Patch delta frame.
    Delta,
    /// Heartbeat.
    Heartbeat,
    /// String-interning request (Host → Server, brittleness 4a).
    InternString,
    /// String-interned response (Server → Host, 4a).
    StringInterned,
}

impl FrameKind {
    fn type_byte(self) -> u8 {
        match self {
            FrameKind::Hello => FRAME_HELLO,
            FrameKind::Init => FRAME_INIT,
            FrameKind::Error => FRAME_ERROR,
            FrameKind::Delta => FRAME_DELTA,
            FrameKind::Heartbeat => FRAME_HEARTBEAT,
            FrameKind::InternString => FRAME_INTERN_STRING,
            FrameKind::StringInterned => FRAME_STRING_INTERNED,
        }
    }

    fn from_type_byte(tag: u8) -> Option<FrameKind> {
        match tag {
            FRAME_HELLO => Some(FrameKind::Hello),
            FRAME_INIT => Some(FrameKind::Init),
            FRAME_ERROR => Some(FrameKind::Error),
            FRAME_DELTA => Some(FrameKind::Delta),
            FRAME_HEARTBEAT => Some(FrameKind::Heartbeat),
            FRAME_INTERN_STRING => Some(FrameKind::InternString),
            FRAME_STRING_INTERNED => Some(FrameKind::StringInterned),
            _ => None,
        }
    }
}

/// Marker type carrying the frame-construction API. Use `Frame::hello`,
/// `Frame::init`, `Frame::delta`, `Frame::error`, `Frame::heartbeat`,
/// `Frame::intern_string` and their `from_*_bytes` decoders.
#[derive(Debug)]
pub struct Frame;

// ── shared primitive helpers ────────────────────────────────────────────────

/// Writes the 6-byte frame header prefix `magic(4) | version(1)`. The
/// `version` is the *source* frame's version when re-encoding a decoded
/// frame, so a v2 fixture round-trips byte-for-byte instead of being
/// silently promoted to v3 by the encoder. New frames built via
/// `Frame::hello(..)` / `Frame::error(..)` etc. carry `PROTOCOL_VERSION`.
fn write_magic_version(w: &mut Writer, version: u8) {
    w.u32(MAGIC);
    w.u8(version);
}

/// Writes the frame-level handler section (Gap G1, Appendix D §D.8 + §D.12):
/// a shared `bytecode` blob, then a `HandlerDef` stream whose `ClosureRef`s
/// index that blob by `bytecode_offset`/`bytecode_len`.
fn write_closures(w: &mut Writer, closures: &[ClosureIR]) -> Result<(), WireError> {
    // Audit H14 cascade: fallible now so an oversized handler closure excerpt
    // or a >65 535-closure program surfaces as `WireError::LengthExceedsU16`.
    // Callers in `encode_into` still `.expect()` at the frame boundary
    // pending the top-level `try_to_bytes` migration.
    if closures.is_empty() {
        encode_bytecode_blob(w, &[])?;
        return Ok(());
    }
    // Sort by `HandlerId` so the emitted blob and handler-def stream are
    // byte-deterministic. Callers accumulate `closures` from
    // `HashMap::values()` iteration in the pipeline (`pipeline.rs`), whose
    // order is randomized per-process by `AHashMap`'s seed — so two runs of
    // the fixture generator produced byte-different handler sections. Sorting
    // here is a single canonicalization point that covers every caller
    // (Init, Delta, dispatch deltas, codegen), rather than requiring the
    // pipeline to sort at each accumulation site. The wire contract only
    // requires each `handler_def` to reference an offset inside the blob; the
    // blob itself is an unordered concatenation, so reordering it changes no
    // semantics.
    let mut closures: Vec<&ClosureIR> = closures.iter().collect();
    closures.sort_by_key(|c| c.id);
    // Wire contract (D.12): a count prefix is written only after a NON-EMPTY
    // blob — the host decoders treat an empty blob as "section over, no count".
    // A closure list that is non-empty but compiles to a zero-byte blob (every
    // handler with empty bytecode) is therefore UNDECODABLE under the contract:
    // the count byte would be misread as the next section by every host.
    // Reject it fail-loud at the encoder boundary instead of emitting bytes
    // that silently corrupt the stream.
    if closures.iter().all(|c| c.bytecode.is_empty()) {
        return Err(WireError::MalformedBytecode {
            context: "frame.closures",
            detail: "handler stream compiles to an empty bytecode blob",
            at: w.buf_len(),
            blob_len: 0,
        });
    }
    // Concatenate every closure's bytecode into one blob and record each
    // closure's offset within it, so the `ClosureRef` indices stay stable.
    //
    // Audit §3.3: use a `HashMap` for O(1) lookup instead of the previous
    // `Vec::iter().find(...)` O(n²) scan (with 1000+ closures that scan ran
    // millions of comparisons per frame on the hot-reload path). Also detect
    // duplicate handler ids: the old `find` returned the *first* entry, so two
    // closures sharing an id silently shipped the first one's bytecode for
    // both. The encode path's documented policy is panic-on-corruption
    // (audit H14), so fail loud here rather than emit wrong bytes.
    let mut blob: Vec<u8> = Vec::new();
    let mut by_id: std::collections::HashMap<HandlerId, (u32, u16)> =
        std::collections::HashMap::with_capacity(closures.len());
    for closure in &closures {
        // Checked (audit H14): a silent truncation would give every
        // subsequent `ClosureRef` a wrong `bytecode_offset`, desyncing the
        // host's slice into the shared blob. Absurd on real input; kept total.
        let offset = u32::try_from(blob.len()).map_err(|_| WireError::LengthExceedsU32 {
            what: "frame.closure_blob.offset",
            n: blob.len(),
        })?;
        blob.extend_from_slice(&closure.bytecode);
        // Audit fix (§3.3 / §3.4): a handler body larger than 65 535 bytes
        // is a legitimate program the user authored — a long chain of
        // statements, a deeply nested `match`. The previous `.expect()`
        // here panicked the pipeline thread, killing the hot-reload frame
        // on valid input. Fail as a warning and emit a zero-length ref
        // instead: the host will surface an InvalidDispatch on the first
        // invocation, which is a visible diagnostic rather than a silent
        // thread death.
        let len = match u16::try_from(closure.bytecode.len()) {
            Ok(len) => len,
            Err(_) => {
                tracing::warn!(
                    handler = ?closure.id,
                    bytecode_len = closure.bytecode.len(),
                    "handler body exceeds u16 length; emitting a zero-length closure ref"
                );
                0
            }
        };
        if by_id.insert(closure.id, (offset, len)).is_some() {
            panic!(
                "duplicate handler id {:#x} in closure stream (audit §3.3)",
                closure.id
            );
        }
    }
    encode_bytecode_blob(w, &blob)?;
    w.count_prefix(closures.len(), "frame.closures")?;
    for closure in &closures {
        let (offset, len) = by_id[&closure.id];
        let closure_ref = flux_syntax::ClosureRef {
            hash: crate::hash_closure(&closure.bytecode, &closure.captured_signals),
            bytecode_offset: offset,
            bytecode_len: len,
            captured_signals: closure.captured_signals.clone(),
            span: closure.span,
            excerpt: closure.excerpt.clone(),
        };
        encode_handler_def(w, closure.id, &closure_ref)?;
    }
    Ok(())
}

/// Validates the magic + version prefix and returns the `frame_type` byte and
/// the remaining payload.
///
/// Rejects a frame whose payload (everything after the 6-byte header) exceeds
/// [`MAX_FRAME_BYTES`] — a defense-in-depth ceiling above the per-dispatch
/// allocation cap, so an attacker cannot force the host to scan/allocate an
/// unbounded buffer (LANE-D, task 3).
fn read_frame_type(bytes: &[u8]) -> Result<(u8, FrameKind, &[u8]), WireError> {
    if bytes.len() < 6 {
        return Err(WireError::Truncated {
            at: 0,
            needed: 6,
            context: "frame.header",
            available: bytes.len(),
        });
    }
    let magic = u32::from_le_bytes(bytes[0..4].try_into().unwrap());
    if magic != MAGIC {
        return Err(WireError::InvalidTag {
            tag: (magic & 0xFF) as u8,
            context: "frame.magic",
            at: 0,
        });
    }
    let version = bytes[4];
    // ADR-0059: accept the current version and the one immediately prior.
    // Anything newer than us is a forward-compat failure (host built for a
    // future spec); anything older than the minimum is a v1 host, which the
    // project no longer ships. Both reject fail-closed before field decode.
    if !(PROTOCOL_VERSION_MIN..=PROTOCOL_VERSION).contains(&version) {
        return Err(WireError::InvalidTag {
            tag: version,
            context: "frame.version",
            at: 4,
        });
    }
    let kind = FrameKind::from_type_byte(bytes[5]).ok_or(WireError::InvalidTag {
        tag: bytes[5],
        context: "frame.type",
        at: 5,
    })?;
    let payload = &bytes[6..];
    if payload.len() > MAX_FRAME_BYTES {
        return Err(WireError::FrameTooLarge {
            context: "frame.payload",
            declared: payload.len(),
            ceiling: MAX_FRAME_BYTES,
        });
    }
    Ok((version, kind, payload))
}

// ── str helpers (not exported by wire.rs) ───────────────────────────────────

/// Capacity guard for [`Frame::from_hello_bytes`], which decodes the Hello
/// payload via raw `pos`/`payload` indexing rather than the `Reader` cursor
/// (LANE-D, OOM hardening). A declared `cap_count` that exceeds the remaining
/// bytes cannot be satisfied, so we reject the frame with `None` instead of
/// letting the later `Vec::with_capacity` attempt a giant allocation.
fn r_ensure_capacity(payload: &[u8], pos: usize, count: usize, _ctx: &'static str) -> Option<()> {
    if count > payload.len().saturating_sub(pos) {
        return None;
    }
    Some(())
}

fn encode_str(w: &mut Writer, s: &str) {
    // Panicking convenience wrapper. Prefer `try_encode_str` in any code path
    // that must not crash on a user-authored payload >64 KB.
    try_encode_str(w, s).expect("frame.string_len: value exceeds wire length limits");
}

/// Fallible length-prefixed string encoder. See [`Writer::u16_len_checked`]
/// for the length-limit contract.
fn try_encode_str(w: &mut Writer, s: &str) -> Result<(), WireError> {
    w.count_prefix(s.len(), "frame.string_len")?;
    w.bytes(s.as_bytes());
    Ok(())
}

/// Reads a length-prefixed UTF-8 string whose length prefix width depends on
/// the frame's protocol version (ADR-0059): v3 uses `u32`, v2 uses `u16`.
///
/// Also used for the `frame.string_len` prefix inside `HelloFrame` and
/// `ErrorFrame` payloads.
fn decode_str(r: &[u8], pos: &mut usize, version: u8) -> Result<String, WireError> {
    let len = if version >= 3 {
        // u32 little-endian
        let b = r.get(*pos..*pos + 4).ok_or(WireError::Truncated {
            at: *pos,
            needed: 4,
            context: "str.len",
            available: r.len(),
        })?;
        *pos += 4;
        u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize
    } else {
        // u16 little-endian
        let b = r.get(*pos..*pos + 2).ok_or(WireError::Truncated {
            at: *pos,
            needed: 2,
            context: "str.len",
            available: r.len(),
        })?;
        *pos += 2;
        u16::from_le_bytes([b[0], b[1]]) as usize
    };
    let raw = r.get(*pos..*pos + len).ok_or(WireError::Truncated {
        at: *pos,
        needed: len,
        context: "str",
        available: r.len(),
    })?;
    *pos += len;
    std::str::from_utf8(raw)
        .map(str::to_owned)
        .map_err(|_| WireError::InvalidUtf8 {
            context: "str",
            at: *pos - len,
        })
}

fn encode_span(w: &mut Writer, span: &Span) {
    w.u32(span.file_id);
    w.u32(span.start);
    w.u32(span.end);
}

fn read_u32(r: &[u8], pos: &mut usize, ctx: &'static str) -> Result<u32, WireError> {
    let b = r.get(*pos..*pos + 4).ok_or(WireError::Truncated {
        at: *pos,
        needed: 4,
        context: ctx,
        available: r.len(),
    })?;
    *pos += 4;
    Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

// ── Hello (D.12.1) ──────────────────────────────────────────────────────────

/// A decoded `Hello` handshake frame (Appendix D §D.12.1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HelloFrame {
    /// Protocol version.
    pub version: u8,
    /// Frame kind (always `Hello`).
    pub kind: FrameKind,
    /// Host platform, e.g. `"ios"` or `"android"`.
    pub platform: String,
    /// Device model string.
    pub device: String,
    /// `(capability, version, features)` triples advertised by the host.
    pub capabilities: Vec<(String, u32, Vec<String>)>,
    /// Optional pairing token. When the server is started with a token, the host
    /// must present the same one or the handshake is rejected (Appendix D §D.12.1,
    /// `flux dev --token`). Absent on the wire means "no token presented".
    pub token: Option<String>,
}

impl Frame {
    /// Builds a `Hello` handshake frame (Appendix D §D.12.1).
    #[must_use]
    pub fn hello(
        platform: &str,
        device: &str,
        capabilities: &[(String, u32, Vec<String>)],
    ) -> HelloFrame {
        HelloFrame {
            version: PROTOCOL_VERSION,
            kind: FrameKind::Hello,
            platform: platform.to_owned(),
            device: device.to_owned(),
            capabilities: capabilities.to_vec(),
            token: None,
        }
    }

    /// Builds a `Hello` handshake frame carrying a pairing `token` (Appendix D
    /// §D.12.1, `flux dev --token`).
    #[must_use]
    pub fn hello_with_token(
        platform: &str,
        device: &str,
        capabilities: &[(String, u32, Vec<String>)],
        token: &str,
    ) -> HelloFrame {
        HelloFrame {
            version: PROTOCOL_VERSION,
            kind: FrameKind::Hello,
            platform: platform.to_owned(),
            device: device.to_owned(),
            capabilities: capabilities.to_vec(),
            token: Some(token.to_owned()),
        }
    }

    /// Decodes a `Hello` frame, or `None` on a malformed/short buffer.
    #[must_use]
    pub fn from_hello_bytes(bytes: &[u8]) -> Option<HelloFrame> {
        let (version, kind, payload) = read_frame_type(bytes).ok()?;
        if kind != FrameKind::Hello {
            return None;
        }
        let mut pos = 0;
        let platform = decode_str(payload, &mut pos, version).ok()?;
        let device = decode_str(payload, &mut pos, version).ok()?;
        let cap_count =
            u16::from_le_bytes([payload.get(pos).copied()?, payload.get(pos + 1).copied()?])
                as usize;
        r_ensure_capacity(payload, pos, cap_count, "hello.capabilities")?;
        pos += 2;
        let mut capabilities = Vec::with_capacity(cap_count);
        for _ in 0..cap_count {
            let name = decode_str(payload, &mut pos, version).ok()?;
            let ver = read_u32(payload, &mut pos, "hello.cap.ver").ok()?;
            let feat_count =
                u16::from_le_bytes([payload.get(pos).copied()?, payload.get(pos + 1).copied()?])
                    as usize;
            pos += 2;
            let mut feats = Vec::with_capacity(feat_count);
            for _ in 0..feat_count {
                feats.push(decode_str(payload, &mut pos, version).ok()?);
            }
            capabilities.push((name, ver, feats));
        }
        // The pairing token (u16 len + utf8) is the final field. It is optional on
        // the wire: an absent/short buffer means "no token presented", which keeps
        // the handshake backward-compatible with hosts built before this field
        // existed. Only the server's configured token policy turns absence into a
        // rejection (Appendix D §D.12.1).
        let token = if pos + 2 <= payload.len() {
            match decode_str(payload, &mut pos, version) {
                Ok(t) if !t.is_empty() => Some(t),
                _ => None,
            }
        } else {
            None
        };
        Some(HelloFrame {
            version,
            kind,
            platform,
            device,
            capabilities,
            token,
        })
    }
}

impl HelloFrame {
    /// Encodes the `Hello` frame per Appendix D §D.12.1.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut w = Writer::new();
        w.set_version(self.version);
        write_magic_version(&mut w, self.version);
        w.u8(self.kind.type_byte());
        encode_str(&mut w, &self.platform);
        encode_str(&mut w, &self.device);
        w.u16_len(self.capabilities.len(), "frame.capabilities");
        for (name, ver, feats) in &self.capabilities {
            encode_str(&mut w, name);
            w.u32(*ver);
            w.u16_len(feats.len(), "frame.capability.features");
            for f in feats {
                encode_str(&mut w, f);
            }
        }
        // Pairing token (version-aware len + utf8: u32 in v3, u16 in v2).
        // Encoded last so older decoders that stop reading after the
        // capabilities still parse this frame; an absent token is written as
        // a zero-length string (treated as "no token"). Must go through
        // `encode_str` (not a hardcoded `u16(0)`) so the prefix width matches
        // this frame's version byte.
        encode_str(&mut w, self.token.as_deref().unwrap_or(""));
        w.into_vec()
    }
}

// ── Init (D.12.2) ────────────────────────────────────────────────────────────

/// A decoded `Init` (full-tree) frame (Appendix D §D.12.2).
#[derive(Clone, Debug)]
pub struct InitFrame {
    /// Protocol version.
    pub version: u8,
    /// Monotonic sequence number.
    pub seq: u32,
    /// Frame kind (always `Init`).
    pub kind: FrameKind,
    /// The full root node of the reactive tree.
    pub root: NodeRef,
    /// The remaining nodes of the reactive tree, flat after `root` (Appendix
    /// D §D.12.2: "Children are referenced by id; the runtime resolves them
    /// from `root + extraNodes`"). The dev server flattens the whole arena into
    /// `root` followed by every descendant, so a host rebuilds the full node
    /// table and renders the tree without a second round-trip.
    pub extra_nodes: Vec<NodeRef>,
    /// Initial signal-graph values.
    pub state_seed: Vec<(SignalId, Value)>,
    /// Source-file path mappings.
    pub source_map: Vec<(FileId, String)>,
    /// The string table the tree resolves against.
    pub string_table: StringTable,
    /// Component-name interning: `(ComponentId, name)` pairs shipped so a host
    /// can resolve each node's adapter from its `ComponentId` (Appendix D §D.9).
    /// Emitted as string-table entries keyed by the `ComponentId` (so the wire
    /// `id` equals the node's `component_id`), distinct from literal-string ids.
    pub component_names: Vec<(ComponentId, String)>,
    /// Handler closures shipped with the tree (Gap G1). Empty when the tree
    /// carries no handlers.
    pub closures: Vec<ClosureIR>,
    /// ADR-0027 (FA-IRWIRE) per-node signal-graph metadata (T13/T14), present
    /// only when the frame carries `FLAG_NODE_HAS_SIGNAL_DEPS`. Empty
    /// otherwise (back-compatible decode).
    pub signal_meta: Vec<NodeSignalMeta>,
}

impl Frame {
    /// Builds an `Init` (full-tree) frame (Appendix D §D.12.2).
    #[must_use]
    #[allow(clippy::too_many_arguments)]
    pub fn init(
        root: &NodeRef,
        extra_nodes: &[NodeRef],
        state_seed: &[(SignalId, Value)],
        source_map: &[(FileId, String)],
        table: &StringTable,
        component_names: &[(ComponentId, String)],
        closures: &[ClosureIR],
        signal_meta: &[NodeSignalMeta],
    ) -> InitFrame {
        InitFrame {
            version: PROTOCOL_VERSION,
            seq: 0,
            kind: FrameKind::Init,
            root: root.clone(),
            extra_nodes: extra_nodes.to_vec(),
            state_seed: state_seed.to_vec(),
            source_map: source_map.to_vec(),
            string_table: table.clone(),
            component_names: component_names.to_vec(),
            closures: closures.to_vec(),
            signal_meta: signal_meta.to_vec(),
        }
    }

    /// Decodes an `Init` frame.
    pub fn from_init_bytes(bytes: &[u8]) -> Result<InitFrame, WireError> {
        let (version, kind, payload) = read_frame_type(bytes)?;
        if kind != FrameKind::Init {
            return Err(WireError::InvalidTag {
                tag: 0,
                context: "frame.kind.init",
                at: 5,
            });
        }
        let mut r = Reader::with_version(payload, version);
        let seq = r.u32("init.seq")?;
        let root = decode_node(&mut r)?;
        // Appendix D §D.12.2: `root` is followed by a `u32` count then every
        // descendant node, flat. The host rebuilds the full node table from these
        // so it can resolve the root's child ids without a second round-trip.
        let extra_count = r.u32("init.extra_count")? as usize;
        r.ensure_capacity(extra_count, "init.extra_count")?;
        let mut extra_nodes = Vec::with_capacity(extra_count);
        for _ in 0..extra_count {
            extra_nodes.push(decode_node(&mut r)?);
        }
        let seed_count = r.count("init.seed")?;
        // Round-21 adversarial: `state_seed` was the one Init section without a
        // capacity guard — a single flipped byte in the seed count drove
        // `Vec::with_capacity(count)` to attempt a ~57 GB allocation and abort
        // the process (allocation failure, not a catchable panic). Every seed
        // entry costs ≥5 wire bytes (sig u32 + value tag), so the existing
        // `ensure_capacity` bound rejects it as truncated.
        r.ensure_capacity(seed_count as usize, "init.seed")?;
        let mut state_seed = Vec::with_capacity(seed_count as usize);
        for _ in 0..seed_count {
            let sig = SignalId::from(r.u32("init.seed.sig")?);
            let val = decode_value(&mut r)?;
            state_seed.push((sig, val));
        }
        let sm_count = r.count("init.srcmap")? as usize;
        r.ensure_capacity(sm_count, "init.srcmap")?;
        let mut source_map = Vec::with_capacity(sm_count);
        for _ in 0..sm_count {
            let fid = FileId::from(r.u32("init.srcmap.file")?);
            let len = r.count("init.srcmap.path.len")? as usize;
            let raw = r.bytes(len, "init.srcmap.path")?;
            let path = std::str::from_utf8(raw).map(str::to_owned).map_err(|_| {
                WireError::InvalidUtf8 {
                    context: "init.srcmap.path",
                    at: r.pos(),
                }
            })?;
            source_map.push((fid, path));
        }
        // D.12.2: `string_count` is a u32.
        let str_count = r.u32("init.string_count")? as usize;
        r.ensure_capacity(str_count, "init.string_count")?;
        let mut entries: Vec<(StringId, String)> = Vec::with_capacity(str_count);
        for _ in 0..str_count {
            entries.push(decode_string_entry(&mut r)?);
        }
        entries.sort_by_key(|(id, _)| *id);
        let mut string_table = StringTable::new();
        for (_, text) in &entries {
            string_table.intern(text);
        }
        // Appendix D §D.9: component-name interning, separate `u16` count then
        // `(u32 ComponentId, utf8 name)` pairs. Mirrors the encoder exactly so
        // the two id spaces never collide on the wire.
        let component_count = r.count("init.component_names.count")? as usize;
        r.ensure_capacity(component_count, "init.component_names")?;
        let mut component_names = Vec::with_capacity(component_count);
        for _ in 0..component_count {
            let cid: ComponentId = r.u32("init.component_names.cid")?;
            let name_len = r.count("init.component_names.name_len")? as usize;
            let name_bytes = r.bytes(name_len, "init.component_names.name")?;
            let name =
                String::from_utf8(name_bytes.to_vec()).map_err(|_| WireError::InvalidTag {
                    tag: 0,
                    context: "init.component_names.name",
                    at: r.pos(),
                })?;
            component_names.push((cid, name));
        }
        // D.12 handler section (Gap G1): a shared bytecode blob followed by a
        // `HandlerDef` stream; each `ClosureRef` indexes the blob.
        let closures = decode_closures(&mut r)?;
        // ADR-0027 (FA-IRWIRE): trailing `signal_meta` section. A 1-byte
        // presence marker ends the Init payload so old decoders (which would
        // otherwise misread the bytes as the next field) know whether the
        // section follows. Back-compatible: absent ⇒ empty `signal_meta`.
        let signal_meta = if r.remaining() > 0 && r.u8("init.signal_meta.present")? != 0 {
            decode_signal_meta_section(&mut r)?
        } else {
            Vec::new()
        };
        Ok(InitFrame {
            version,
            seq,
            kind,
            root,
            extra_nodes,
            state_seed,
            source_map,
            string_table,
            component_names,
            closures,
            signal_meta,
        })
    }
}

/// Decodes a frame's handler section: the shared bytecode blob (D.12) followed
/// by a `HandlerDef` stream (D.8). Each `HandlerDef`'s `ClosureRef` indexes the
/// blob by `bytecode_offset`/`bytecode_len`. An empty blob means no handlers.
fn decode_closures(r: &mut Reader<'_>) -> Result<Vec<ClosureIR>, WireError> {
    let blob = decode_bytecode_blob(r)?;
    // Wire contract (D.12, mirrored by the Kotlin/Swift host decoders): an
    // empty blob means NO count follows — the encoder writes a count prefix
    // only for a non-empty blob. Reading a count here unconditionally would
    // consume the next section's bytes (e.g. the Init `signal_meta` presence
    // flag) as handler data. A stream of handlers that all carry empty
    // bytecode would be ambiguous under this contract, so the encoder
    // rejects it fail-loud (see `write_closures`).
    if blob.is_empty() {
        return Ok(Vec::new());
    }
    // LANE-D (task 2): the decoded bytecode blob must be a self-consistent
    // program before the VM runs it. `validate_bytecode` rejects truncated
    // operands, out-of-range jump targets, and unknown opcodes, so the VM
    // never indexes out of bounds on a crafted closure.
    validate_bytecode(&blob)?;
    let handler_count = r.count("closures.count")? as usize;
    // Audit §3.2: bound the count by the *minimum encoded size* of one
    // HandlerDef on the wire, not by `blob.len()`. Every HandlerDef occupies
    // at least 20 bytes (id 4 + hash 8 + offset 4 + len 2 + captures count 2
    // + span 12 + excerpt-len 2 = 34, rounded down to a conservative 20).
    // The previous `blob.len().saturating_add(1)` guard permitted
    // `Vec::with_capacity(handler_count)` of ~120-byte `ClosureIR`s to be
    // driven by a 1 MB frame's blob length — a ~100× transient memory
    // amplification that a repeated malformed frame turns into a memory-
    // pressure DoS. With this bound, a 1 MB frame can claim at most ~50k
    // handlers (~6 MB transient, comparable to the frame itself).
    const MIN_HANDLER_DEF_BYTES: usize = 20;
    let max_possible = r.remaining() / MIN_HANDLER_DEF_BYTES + 1;
    if handler_count > max_possible {
        return Err(WireError::MalformedBytecode {
            context: "closures.count",
            detail: "truncated-operands",
            at: r.pos(),
            blob_len: blob.len(),
        });
    }
    let mut closures = Vec::with_capacity(handler_count);
    for _ in 0..handler_count {
        let (id, closure_ref) = decode_handler_def(r)?;
        let start = closure_ref.bytecode_offset as usize;
        let end = start + usize::from(closure_ref.bytecode_len);
        let bytecode = blob
            .get(start..end)
            .ok_or(WireError::Truncated {
                at: start,
                needed: end.saturating_sub(start),
                context: "closure.bytecode",
                available: blob.len(),
            })?
            .to_vec();
        closures.push(ClosureIR {
            id,
            bytecode,
            captured_signals: closure_ref.captured_signals,
            span: closure_ref.span,
            excerpt: closure_ref.excerpt,
            param_types: Vec::new(),
            return_type: flux_syntax::TypeId::from(0u32),
        });
    }
    Ok(closures)
}

impl InitFrame {
    /// Fallible convenience: encodes to a fresh `Vec<u8>`.
    ///
    /// # Errors
    ///
    /// See [`Self::try_encode_into`].
    pub fn try_to_bytes(&self) -> Result<Vec<u8>, WireError> {
        let mut buf = Vec::new();
        self.try_encode_into(&mut buf)?;
        Ok(buf)
    }

    /// Encodes the `Init` frame per Appendix D §D.1 + §D.12.2 + §D.12 handler section.
    ///
    /// Panics on encoder overflow. Prefer [`Self::try_to_bytes`] in production.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        self.try_to_bytes()
            .expect("frame.init.to_bytes: value exceeds wire length limits")
    }

    /// Encodes this frame, appending to `buf` (which is cleared first).
    ///
    /// The dev server emits an `Init` when a host (re)connects; reusing one
    /// scratch buffer avoids a fresh heap allocation per connection (OPT-B),
    /// and keeps `to_bytes` semantically identical for callers/tests.
    /// Fallible frame encoder. Returns [`WireError::LengthExceedsU16`] when a
    /// length-prefixed section exceeds the wire format's `u16` width.
    ///
    /// # Errors
    ///
    /// Returns [`WireError::LengthExceedsU16`] on any oversized prop value,
    /// state seed, source path, interned string, component name, handler
    /// bytecode blob, closure excerpt, or signal-meta section.
    pub fn try_encode_into(&self, buf: &mut Vec<u8>) -> Result<(), WireError> {
        let mut w = Writer::from_vec(std::mem::take(buf));
        w.set_version(self.version);
        write_magic_version(&mut w, self.version);
        w.u8(self.kind.type_byte());
        w.u32(self.seq);
        encode_node(&mut w, &self.root)?;
        // Appendix D §D.12.2: the full tree is `root` followed by every
        // descendant, flat, so the host rebuilds the complete node table from
        // one frame. A `u32` count prefixes the extras.
        // Checked (audit H14): v3 already widened this prefix; the count
        // itself is u32 in both v2 and v3, so a silent `as u32` would only
        // trigger on >4 GiB of descendants — still, keep the encoder total.
        w.u32_len_checked(self.extra_nodes.len(), "frame.extra_nodes")?;
        for node in &self.extra_nodes {
            encode_node(&mut w, node)?;
        }
        w.count_prefix(self.state_seed.len(), "frame.state_seed")?;
        for (sig, val) in &self.state_seed {
            w.u32(*sig);
            encode_value(&mut w, val)?;
        }
        w.count_prefix(self.source_map.len(), "frame.source_map")?;
        for (fid, path) in &self.source_map {
            w.u32(*fid);
            try_encode_str(&mut w, path)?;
        }
        let entries: Vec<(StringId, String)> = self
            .string_table
            .iter()
            .map(|(id, text)| (id, text.to_owned()))
            .collect();
        // D.12.2: `string_count` is a u32.
        w.u32_len_checked(entries.len(), "frame.string_count")?;
        for (id, text) in &entries {
            encode_string_entry(&mut w, *id, text)?;
        }
        w.count_prefix(self.component_names.len(), "frame.component_names")?;
        for (cid, name) in &self.component_names {
            w.u32(*cid);
            try_encode_str(&mut w, name)?;
        }
        write_closures(&mut w, &self.closures)?;
        if !self.signal_meta.is_empty() {
            w.u8(1);
            encode_signal_meta_section(&mut w, &self.signal_meta)?;
        } else {
            w.u8(0);
        }
        *buf = w.into_vec();
        Ok(())
    }

    /// Encodes this frame, appending to `buf` (which is cleared first).
    ///
    /// Panics on encoder overflow — prefer [`Self::try_encode_into`] in
    /// production paths. The dev server migrated to the fallible API so a
    /// user-authored program too large for the wire format surfaces as a
    /// typed `Error` frame instead of killing the pipeline thread (audit H14).
    pub fn encode_into(&self, buf: &mut Vec<u8>) {
        self.try_encode_into(buf)
            .expect("frame.init.encode: value exceeds wire length limits");
    }
}

// ── Delta (D.1) ──────────────────────────────────────────────────────────────

/// A decoded `Delta` (patch) frame.
#[derive(Clone, Debug)]
pub struct DeltaFrame {
    /// Protocol version.
    pub version: u8,
    /// Monotonic sequence number.
    pub seq: u32,
    /// Frame kind (always `Delta`).
    pub kind: FrameKind,
    /// Delta flags (D.1 bitfield).
    pub flags: u8,
    /// Patch stream.
    pub patches: Vec<Patch>,
    /// Newly interned strings carried by this frame.
    pub strings: Vec<(StringId, String)>,
    /// Handler closures carried by this frame (Gap G1). Empty when the delta
    /// introduces no new handlers.
    pub closures: Vec<ClosureIR>,
    /// ADR-0027 (FA-IRWIRE) per-node signal-graph metadata (T13/T14), present
    /// only when `flags` carries `FLAG_NODE_HAS_SIGNAL_DEPS`. Empty otherwise
    /// (back-compatible decode).
    pub signal_meta: Vec<NodeSignalMeta>,
}

impl Frame {
    /// Builds a `Delta` frame carrying `patches`, a string delta and a handler
    /// closure delta.
    #[must_use]
    pub fn delta(
        seq: u32,
        flags: u8,
        patches: &[Patch],
        strings: &[(StringId, String)],
        closures: &[ClosureIR],
        signal_meta: &[NodeSignalMeta],
    ) -> DeltaFrame {
        DeltaFrame {
            version: PROTOCOL_VERSION,
            seq,
            kind: FrameKind::Delta,
            flags,
            patches: patches.to_vec(),
            strings: strings.to_vec(),
            closures: closures.to_vec(),
            signal_meta: signal_meta.to_vec(),
        }
    }

    /// Decodes a `Delta` frame.
    pub fn from_delta_bytes(bytes: &[u8]) -> Result<DeltaFrame, WireError> {
        let (version, kind, payload) = read_frame_type(bytes)?;
        if kind != FrameKind::Delta {
            return Err(WireError::InvalidTag {
                tag: 0,
                context: "frame.kind.delta",
                at: 5,
            });
        }
        // Read the fixed D.1 header through the bounds-checked `Reader` rather
        // than raw indexing. The header is `seq(4) flags(1) patch_count(2)
        // handler_count(2) string_count(2)` = 11 bytes; indexing `payload[10]`
        // when the payload is exactly 10 bytes would panic on attacker input
        // (libFuzzer flagged this as an out-of-bounds read → abort). The `Reader`
        // yields `WireError::Truncated` instead, so the decoder stays total.
        let mut r = Reader::with_version(payload, version);
        let seq = r.u32("delta.seq")?;
        let flags = r.u8("delta.flags")?;
        let patch_count = r.count("delta.patch_count")? as usize;
        let handler_count = r.count("delta.handler_count")? as usize;
        let str_count = r.count("delta.string_count")? as usize;
        // Round-21 adversarial: the guards below ran *after* `with_capacity`,
        // so a mutated count still triggered the huge allocation before the
        // check could reject it. Allocate only once the count is proven
        // satisfiable by the remaining bytes.
        r.ensure_capacity(patch_count, "delta.patches")?;
        let mut patches = Vec::with_capacity(patch_count);
        for _ in 0..patch_count {
            patches.push(decode_patch(&mut r)?);
        }
        r.ensure_capacity(str_count, "delta.strings")?;
        let mut strings = Vec::with_capacity(str_count);
        for _ in 0..str_count {
            strings.push(decode_string_entry(&mut r)?);
        }
        // D.12 handler section (Gap G1): shared blob, then HandlerDef stream.
        let closures = decode_closures(&mut r)?;
        // T-316.6: validate the D.1 `handler_count` header against the decoded
        // closure count. A mismatch means the server and host disagree on layout.
        if closures.len() != handler_count {
            return Err(WireError::HandlerCountMismatch {
                at: r.pos(),
                expected: handler_count as u32,
                // Diagnostic-only field: saturate rather than panic/truncate.
                // A silently-wrapped count here changes only the message, but
                // saturating keeps the value honest (audit H14 consistency).
                actual: u32::try_from(closures.len()).unwrap_or(u32::MAX),
            });
        }
        // ADR-0027 (FA-IRWIRE): `signal_meta` section, present only when the
        // Delta `flags` carry `FLAG_NODE_HAS_SIGNAL_DEPS`.
        let signal_meta = if flags & FLAG_NODE_HAS_SIGNAL_DEPS != 0 {
            decode_signal_meta_section(&mut r)?
        } else {
            Vec::new()
        };
        Ok(DeltaFrame {
            version,
            seq,
            kind,
            flags,
            patches,
            strings,
            closures,
            signal_meta,
        })
    }
}

impl DeltaFrame {
    /// Fallible convenience: encodes to a fresh `Vec<u8>`.
    ///
    /// # Errors
    ///
    /// See [`Self::try_encode_into`].
    pub fn try_to_bytes(&self) -> Result<Vec<u8>, WireError> {
        let mut buf = Vec::new();
        self.try_encode_into(&mut buf)?;
        Ok(buf)
    }

    /// Encodes the `Delta` frame per Appendix D §D.1 + §D.2/§D.9 + §D.12 handler section.
    ///
    /// Panics on encoder overflow. Prefer [`Self::try_to_bytes`] in production.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        self.try_to_bytes()
            .expect("frame.delta.to_bytes: value exceeds wire length limits")
    }

    /// Encodes this frame, appending to `buf` (which is cleared first).
    ///
    /// The dev server emits a `Delta` on every hot-reload edit; reusing one
    /// scratch buffer across frames avoids a fresh heap allocation per edit
    /// (OPT-B). `buf` keeps its capacity between calls, so after warm-up the
    /// hot path performs no allocation at all.
    /// Fallible frame encoder. Returns [`WireError::LengthExceedsU16`] when a
    /// length-prefixed section exceeds the wire format's `u16` width.
    ///
    /// # Errors
    ///
    /// Returns [`WireError::LengthExceedsU16`] on an oversized patch count,
    /// closure count, string delta, or signal-meta section — the exact
    /// "user authored too many of something" case the audit's H14 called out.
    pub fn try_encode_into(&self, buf: &mut Vec<u8>) -> Result<(), WireError> {
        let mut w = Writer::from_vec(std::mem::take(buf));
        w.set_version(self.version);
        write_magic_version(&mut w, self.version);
        w.u8(self.kind.type_byte());
        w.u32(self.seq);
        w.u8(self.flags);
        w.count_prefix(self.patches.len(), "frame.patches")?;
        w.count_prefix(self.closures.len(), "frame.closures")?;
        w.count_prefix(self.strings.len(), "frame.strings")?;
        for patch in &self.patches {
            encode_patch(&mut w, patch)?;
        }
        for (id, text) in &self.strings {
            encode_string_entry(&mut w, *id, text)?;
        }
        write_closures(&mut w, &self.closures)?;
        if self.flags & FLAG_NODE_HAS_SIGNAL_DEPS != 0 {
            encode_signal_meta_section(&mut w, &self.signal_meta)?;
        }
        *buf = w.into_vec();
        Ok(())
    }

    /// Encodes this frame, appending to `buf` (which is cleared first).
    ///
    /// Panics on encoder overflow — prefer [`Self::try_encode_into`] in
    /// production paths (see the `InitFrame` counterpart for the H14
    /// rationale).
    pub fn encode_into(&self, buf: &mut Vec<u8>) {
        self.try_encode_into(buf)
            .expect("frame.delta.encode: value exceeds wire length limits");
    }
}

// ── Error (D.12.3) ──────────────────────────────────────────────────────────

/// A decoded `Error` frame (Appendix D §D.12.3).
#[derive(Clone, Debug)]
pub struct ErrorFrame {
    /// Protocol version.
    pub version: u8,
    /// Monotonic sequence number.
    pub seq: u32,
    /// Frame kind (always `Error`).
    pub kind: FrameKind,
    /// Human-readable error message.
    pub message: String,
    /// Source span where the error occurred, if known.
    pub span: Option<Span>,
    /// Server-computed source excerpt (path:line:col + snippet) for the cited
    /// span (ADR-0057). `None` when the server had no source text for `span`.
    pub excerpt: Option<SourceExcerpt>,
}

impl Frame {
    /// Builds an `Error` frame.
    #[must_use]
    pub fn error(
        seq: u32,
        message: &str,
        span: Option<Span>,
        excerpt: Option<SourceExcerpt>,
    ) -> ErrorFrame {
        ErrorFrame {
            version: PROTOCOL_VERSION,
            seq,
            kind: FrameKind::Error,
            message: message.to_owned(),
            span,
            excerpt,
        }
    }

    /// Decodes an `Error` frame.
    pub fn from_error_bytes(bytes: &[u8]) -> Result<ErrorFrame, WireError> {
        let (version, kind, payload) = read_frame_type(bytes)?;
        if kind != FrameKind::Error {
            return Err(WireError::InvalidTag {
                tag: 0,
                context: "frame.kind.error",
                at: 5,
            });
        }
        let mut r = Reader::with_version(payload, version);
        let seq = r.u32("error.seq")?;
        let msg_len = r.count("error.msg.len")? as usize;
        let raw = r.bytes(msg_len, "error.msg")?;
        let message =
            std::str::from_utf8(raw)
                .map(str::to_owned)
                .map_err(|_| WireError::InvalidUtf8 {
                    context: "error.msg",
                    at: r.pos(),
                })?;
        let has_span = r.u8("error.span_flag")?;
        let span = if has_span != 0 {
            Some(decode_span_from_reader(&mut r)?)
        } else {
            None
        };
        // ADR-0057: trailing server-computed excerpt for the cited span.
        let excerpt = if r.u8("error.excerpt.present")? != 0 {
            Some(SourceExcerpt {
                file_id: FileId::from(r.u32("error.excerpt.file")?),
                byte_start: r.u32("error.excerpt.start")?,
                byte_end: r.u32("error.excerpt.end")?,
                line: r.u16("error.excerpt.line")?,
                col: r.u16("error.excerpt.col")?,
                snippet: crate::wire::decode_str(&mut r, "error.excerpt.snippet")?,
            })
        } else {
            None
        };
        Ok(ErrorFrame {
            version,
            seq,
            kind,
            message,
            span,
            excerpt,
        })
    }
}

/// Decodes a `Span` from the shared `Reader` (mirrors `decode_span` but on the
/// reader type the Error frame uses).
fn decode_span_from_reader(r: &mut Reader<'_>) -> Result<Span, WireError> {
    let file_id = r.u32("span.file")?;
    let start = r.u32("span.start")?;
    let end = r.u32("span.end")?;
    Ok(Span::new(file_id, start, end))
}

impl ErrorFrame {
    /// Encodes the `Error` frame per Appendix D §D.1 + §D.12.3.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut w = Writer::new();
        w.set_version(self.version);
        write_magic_version(&mut w, self.version);
        w.u8(self.kind.type_byte());
        w.u32(self.seq);
        encode_str(&mut w, &self.message);
        match &self.span {
            Some(span) => {
                w.u8(1);
                encode_span(&mut w, span);
            }
            None => w.u8(0),
        }
        // ADR-0057: trailing server-computed excerpt for the cited span.
        match &self.excerpt {
            Some(ex) => {
                w.u8(1);
                w.u32(ex.file_id);
                w.u32(ex.byte_start);
                w.u32(ex.byte_end);
                w.u16(ex.line);
                w.u16(ex.col);
                encode_str(&mut w, &ex.snippet);
            }
            None => w.u8(0),
        }
        w.into_vec()
    }
}

// ── Heartbeat (D.12.5) ──────────────────────────────────────────────────────

/// A decoded `Heartbeat` frame (Appendix D §D.12.5).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeartbeatFrame {
    /// Protocol version.
    pub version: u8,
    /// Monotonic sequence number.
    pub seq: u32,
    /// Frame kind (always `Heartbeat`).
    pub kind: FrameKind,
}

impl Frame {
    /// Builds a `Heartbeat` frame.
    #[must_use]
    pub fn heartbeat(seq: u32) -> HeartbeatFrame {
        HeartbeatFrame {
            version: PROTOCOL_VERSION,
            seq,
            kind: FrameKind::Heartbeat,
        }
    }

    /// Decodes a `Heartbeat` frame.
    #[must_use]
    pub fn from_heartbeat_bytes(bytes: &[u8]) -> Option<HeartbeatFrame> {
        let (version, kind, payload) = read_frame_type(bytes).ok()?;
        if kind != FrameKind::Heartbeat {
            return None;
        }
        if payload.len() < 4 {
            return None;
        }
        let seq = u32::from_le_bytes(payload[0..4].try_into().unwrap());
        Some(HeartbeatFrame { version, seq, kind })
    }
}

impl HeartbeatFrame {
    /// Encodes the `Heartbeat` frame per Appendix D §D.12.5.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut w = Writer::new();
        w.set_version(self.version);
        write_magic_version(&mut w, self.version);
        w.u8(self.kind.type_byte());
        w.u32(self.seq);
        w.into_vec()
    }
}

// ── InternString / StringInterned (brittleness 4a) ─────────────────────────

/// A decoded `InternString` request frame (Appendix D §D.12.6).
///
/// The host sends raw UTF-8 bytes (a string it needs a canonical id for) and
/// expects a [`StringInternedFrame`] back carrying the server-assigned
/// [`StringId`]. This retires the host-side `synthetic_str_id` fallback: every
/// id that flows across the wire is now produced by the server's string table
/// and is therefore `< [STRING_ID_CANONICAL_CEILING]`.
///
/// Layout (after the shared `magic(4) version(1) frame_type(1)` prefix):
/// `len(u16) | bytes(len)`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InternStringFrame {
    /// Protocol version.
    pub version: u8,
    /// Frame kind (always `InternString`).
    pub kind: FrameKind,
    /// Length of `bytes`, in UTF-8 code units.
    pub len: u16,
    /// The raw UTF-8 payload to intern.
    pub bytes: Vec<u8>,
}

impl Frame {
    /// Builds an `InternString` request frame from raw bytes (Appendix D §D.12.6).
    #[must_use]
    pub fn intern_string(bytes: &[u8]) -> InternStringFrame {
        InternStringFrame {
            version: PROTOCOL_VERSION,
            kind: FrameKind::InternString,
            len: u16::try_from(bytes.len())
                .expect("InternString payload exceeds u16 len (audit H14)"),
            bytes: bytes.to_vec(),
        }
    }

    /// Decodes an `InternString` frame, or `None` on a malformed/short buffer.
    #[must_use]
    pub fn from_intern_string_bytes(bytes: &[u8]) -> Option<InternStringFrame> {
        let (version, kind, payload) = read_frame_type(bytes).ok()?;
        if kind != FrameKind::InternString {
            return None;
        }
        if payload.len() < 2 {
            return None;
        }
        let len = u16::from_le_bytes([payload[0], payload[1]]) as usize;
        let raw = payload.get(2..2 + len)?;
        Some(InternStringFrame {
            version,
            kind,
            len: u16::try_from(len).expect("InternString payload exceeds u16 len (audit H14)"),
            bytes: raw.to_vec(),
        })
    }
}

impl InternStringFrame {
    /// Encodes the `InternString` frame per Appendix D §D.12.6.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut w = Writer::new();
        w.set_version(self.version);
        write_magic_version(&mut w, self.version);
        w.u8(self.kind.type_byte());
        w.u16(self.len);
        w.bytes(&self.bytes);
        w.into_vec()
    }

    /// Returns the payload as a string, validating UTF-8.
    ///
    /// A host may only ever send valid UTF-8 over this frame; a non-UTF-8
    /// payload is a protocol violation and yields `None` rather than a
    /// silently-corrupt intern.
    #[must_use]
    pub fn as_str(&self) -> Option<&str> {
        std::str::from_utf8(&self.bytes).ok()
    }

    /// Interns this frame's bytes into `table` and returns the server's
    /// canonical [`StringInternedFrame`] response.
    ///
    /// The id is `table.intern`'s result, which is always `< [STRING_ID_CANONICAL_CEILING]`
    /// by construction — that invariant is what lets the host drop its synthetic
    /// fallback.
    #[must_use]
    pub fn intern_into(&self, table: &mut StringTable) -> StringInternedFrame {
        let id = match self.as_str() {
            Some(valid) => table.intern(valid),
            None => {
                tracing::warn!(
                    "InternString payload was not valid UTF-8; interning fallback empty string"
                );
                table.intern("")
            }
        };
        StringInternedFrame::new(id)
    }
}

/// A decoded `StringInterned` response frame (Appendix D §D.12.7).
///
/// Carries the canonical [`StringId`] the server assigned for an
/// [`InternStringFrame`] request. The id is `< [STRING_ID_CANONICAL_CEILING]`
/// (see [`InternStringFrame::intern_into`]).
///
/// Layout (after the shared `magic(4) version(1) frame_type(1)` prefix):
/// `id(u32)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StringInternedFrame {
    /// Protocol version.
    pub version: u8,
    /// Frame kind (always `StringInterned`).
    pub kind: FrameKind,
    /// The canonical string id assigned by the server.
    pub id: u32,
}

impl StringInternedFrame {
    /// Builds a `StringInterned` response frame (Appendix D §D.12.7).
    ///
    /// # Panics
    ///
    /// Panics if `id >= STRING_ID_CANONICAL_CEILING`. That bit range is reserved
    /// for host-side synthetic fallbacks that must never cross the wire (AGENTS.md
    /// §3.8 — canonicality is absolute). A `StringInterned` frame carries a
    /// server-assigned id, and the server's `StringTable` assigns ids densely
    /// from zero, so any id at/above the ceiling is a bug in the emit path, not a
    /// legitimate value. Failing here (rather than logging) is what makes the
    /// build/CI red if a wire path ever synthesizes a ≥-ceiling id (FLUX-084).
    #[must_use]
    pub fn new(id: u32) -> Self {
        assert!(
            id < STRING_ID_CANONICAL_CEILING,
            "StringInterned id {:#010x} must be canonical (< {:#010x}); a >=ceiling id \
             is a synthetic fallback that must never be emitted on the wire",
            id,
            STRING_ID_CANONICAL_CEILING,
        );
        Self {
            version: PROTOCOL_VERSION,
            kind: FrameKind::StringInterned,
            id,
        }
    }

    /// Encodes the `StringInterned` frame per Appendix D §D.12.7.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut w = Writer::new();
        w.set_version(self.version);
        write_magic_version(&mut w, self.version);
        w.u8(self.kind.type_byte());
        w.u32(self.id);
        w.into_vec()
    }
}

impl Frame {
    /// Decodes a `StringInterned` frame, or `None` on a malformed/short buffer.
    #[must_use]
    pub fn from_string_interned_bytes(bytes: &[u8]) -> Option<StringInternedFrame> {
        let (version, kind, payload) = read_frame_type(bytes).ok()?;
        if kind != FrameKind::StringInterned {
            return None;
        }
        if payload.len() < 4 {
            return None;
        }
        let id = u32::from_le_bytes(payload[0..4].try_into().unwrap());
        Some(StringInternedFrame { version, kind, id })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use flux_syntax::StringTable;

    #[test]
    fn intern_string_round_trips_bytes() {
        let payload = b"Hello, Flux";
        let frame = Frame::intern_string(payload);
        assert_eq!(frame.len as usize, payload.len());
        assert_eq!(frame.bytes, payload);
        let bytes = frame.to_bytes();
        let decoded = Frame::from_intern_string_bytes(&bytes).expect("decode");
        assert_eq!(decoded.bytes, payload);
        assert_eq!(decoded.as_str(), Some("Hello, Flux"));
        assert_eq!(decoded.kind, FrameKind::InternString);
    }

    #[test]
    fn string_interned_round_trips_id() {
        let frame = StringInternedFrame::new(0x0000_1234);
        let bytes = frame.to_bytes();
        let decoded = Frame::from_string_interned_bytes(&bytes).expect("decode");
        assert_eq!(decoded.id, 0x0000_1234);
        assert_eq!(decoded.kind, FrameKind::StringInterned);
    }

    #[test]
    fn intern_string_yields_canonical_id_below_ceiling() {
        let mut table = StringTable::new();
        let req = Frame::intern_string(b"Column");
        let resp = req.intern_into(&mut table);
        assert!(
            resp.id < STRING_ID_CANONICAL_CEILING,
            "canonical id {:#010x} must be below {:#010x}",
            resp.id,
            STRING_ID_CANONICAL_CEILING,
        );
        // Re-interning the same bytes returns the same id (table authority).
        let again = req.intern_into(&mut table);
        assert_eq!(again.id, resp.id);
        assert_eq!(table.resolve(resp.id), Some("Column"));
    }

    #[test]
    fn intern_string_then_interned_round_trip_proxy() {
        // Proxy the host path: host sends InternString -> server interns ->
        // server replies StringInterned -> host decodes id.
        let mut table = StringTable::new();
        let req = Frame::intern_string(b"Button");
        let encoded_req = req.to_bytes();
        let decoded_req = Frame::from_intern_string_bytes(&encoded_req).expect("req");
        let resp = decoded_req.intern_into(&mut table);
        let encoded_resp = resp.to_bytes();
        let decoded_resp = Frame::from_string_interned_bytes(&encoded_resp).expect("resp");
        assert!(
            decoded_resp.id < STRING_ID_CANONICAL_CEILING,
            "interned id must be canonical (< {:#010x})",
            STRING_ID_CANONICAL_CEILING,
        );
    }

    #[test]
    fn intern_string_rejects_wrong_frame_kind() {
        // A Heartbeat frame must not decode as InternString.
        let hb = Frame::heartbeat(7).to_bytes();
        assert!(Frame::from_intern_string_bytes(&hb).is_none());
    }

    #[test]
    fn hello_roundtrip_token_none_and_some() {
        // No token: the decoder must recover `None` (backward compat), never the
        // server's configured token.
        let none = Frame::hello("ios", "test", &[]).to_bytes();
        let decoded = Frame::from_hello_bytes(&none).expect("decodes");
        assert_eq!(decoded.token, None, "hello without token decodes to None");

        // With token: the decoder must recover the exact token.
        let some = Frame::hello_with_token("ios", "test", &[], "secret").to_bytes();
        let decoded = Frame::from_hello_bytes(&some).expect("decodes");
        assert_eq!(decoded.token, Some("secret".to_owned()), "token recovered");
    }

    #[test]
    fn string_interned_normal_id_is_canonical_below_ceiling() {
        // The everyday emit path: a server-assigned id (dense from zero) builds a
        // frame and round-trips unchanged, and is well below the ceiling.
        let frame = StringInternedFrame::new(1234);
        assert!(
            frame.id < STRING_ID_CANONICAL_CEILING,
            "canonical id must be below the ceiling",
        );
        let decoded = Frame::from_string_interned_bytes(&frame.to_bytes()).expect("decode");
        assert_eq!(decoded.id, 1234);
    }

    #[test]
    #[should_panic(expected = "must be canonical")]
    fn string_interned_above_ceiling_rejected_at_emit() {
        // FLUX-084: the emit constructor must hard-fail (not log) on an id at or
        // above `STRING_ID_CANONICAL_CEILING`, so a wire path that synthesizes a
        // synthetic fallback id turns the build/CI red. This test is the
        // regression guard: if the assertion in `StringInternedFrame::new` is ever
        // removed, this test stops panicking and FAILS.
        let _ = StringInternedFrame::new(STRING_ID_CANONICAL_CEILING);
    }
}
