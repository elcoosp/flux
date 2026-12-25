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
//!
//! # Module layout (FLUX-088 split of the former 1563-line `frame.rs`)
//!
//! One single-responsibility module per frame type, plus a shared core; this
//! file keeps only the frame-level vocabulary (protocol constants, bit flags,
//! [`FrameKind`], the [`Frame`] construction marker) and the re-exports that
//! make the split invisible to every consumer (`crate::frame::HelloFrame`,
//! `pub use frame::{...}` in `lib.rs`, …):
//!
//! - [`core`] — shared encode/decode primitives (header prefix, handler
//!   section, `frame_type` validation, string/span helpers).
//! - [`hello`] / [`init`] / [`delta`] / [`error`] / [`heartbeat`] / [`intern`]
//!   — one per wire frame type.
//! - [`tests`] — the moved unit tests; round-trip + fixture suites remain in
//!   `crates/flux-ir-serde/tests/`.

mod core;
mod delta;
mod error;
mod heartbeat;
mod hello;
mod init;
mod intern;
mod str;
#[cfg(test)]
mod tests;

// --- Public API (unchanged from the pre-split surface) ----------------------
pub use delta::DeltaFrame;
pub use error::ErrorFrame;
pub use heartbeat::HeartbeatFrame;
pub use hello::HelloFrame;
pub use init::InitFrame;
pub use intern::{InternStringFrame, StringInternedFrame};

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
/// Delta encoder here leaves `flags` at 0 by default, so most constants are not
/// referenced in-tree — they are re-exported from the crate root (`lib.rs`) as
/// the normative bit map, which is what keeps them outside `dead_code`'s reach;
/// only `FLAG_ERROR` stays crate-internal.
/// Full-tree dump flag (reserved).
pub const FLAG_FULL_TREE: u8 = 1 << 0;
/// Error frame flag.
// Crate-internal only (not re-exported), hence the allow instead of a dead
// pub re-export; kept as the normative D.1 bit map.
#[allow(dead_code)]
pub const FLAG_ERROR: u8 = 1 << 1;
/// Heartbeat flag.
pub const FLAG_HEARTBEAT: u8 = 1 << 2;
/// Carries a `StateDelta` after the strings.
pub const FLAG_HAS_STATE_DELTA: u8 = 1 << 3;
/// Carries a `SourceMapDelta` after the state delta.
pub const FLAG_HAS_SRC_MAP_DELTA: u8 = 1 << 4;
/// Carries a `StringEntry` delta (otherwise `string_count` is 0).
pub const FLAG_HAS_STRING_DELTA: u8 = 1 << 5;
/// **ADR-0027 (FA-IRWIRE):** carries a `signal_meta` section — the per-node
/// `signal_deps` / `prop_thunk` / `prop_layout` metadata (T13/T14).
///
/// **Bit assignment is provisional** — reserved here pending Appendix D
/// ratification by the wire-spec owner. Do not assume this exact bit in the
/// production host decoders. See `docs/spawn/fresh/FA-IRWIRE-signal-deps-thunks.md`
/// (OQ-2) and flag the chosen index (`1 << 6`, the first free bit after the
/// D.1 layout's `1<<5`) to the orchestrator for ratification.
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
