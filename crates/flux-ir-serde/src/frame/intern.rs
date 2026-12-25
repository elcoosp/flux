//! `InternString` / `StringInterned` frames (Appendix D §D.12.6–§D.12.7,
//! brittleness 4a) — the host→server string-interning round trip that
//! retires host-side synthetic string ids. FLUX-088 split of former
//! `frame.rs`.

use super::core::{read_frame_type, write_magic_version};
use super::{Frame, FrameKind, PROTOCOL_VERSION, STRING_ID_CANONICAL_CEILING};
use crate::wire::Writer;
use flux_syntax::StringTable;

/// A decoded `InternString` request frame (Appendix D §D.12.6).
///
/// The host sends raw UTF-8 bytes (a string it needs a canonical id for) and
/// expects a [`StringInternedFrame`] back carrying the server-assigned
/// `StringId`. This retires the host-side `synthetic_str_id` fallback: every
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
/// Carries the canonical `StringId` the server assigned for an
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
