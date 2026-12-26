//! The two decoders the rejection contract checks.
//!
//! [`ReferenceDecoder`] drives the real `flux-ir-serde` Rust decoders and is the
//! source of truth; [`HostDecoder`] models the fail-closed header check both
//! production Swift/Kotlin `FrameDeserializer`s must honor (the model is the
//! testable specification of their behavior).

use crate::error_frame::contract::{Rejection, WireErrorKind};
use flux_ir_serde::{Frame, FrameKind, MAGIC, PROTOCOL_VERSION};

/// The Rust reference decoder path (the real `flux-ir-serde` decoders).
///
/// This is the source of truth the modeled host decoder is checked against.
#[derive(Debug)]
pub struct ReferenceDecoder;

impl ReferenceDecoder {
    /// Decodes `bytes` through the real Rust frame decoders, reporting the
    /// canonical [`Rejection`].
    ///
    /// Audit fix (§8 / error_frame): the previous version only tried
    /// `from_error_bytes` and `from_hello_bytes`, so a **valid** `Delta`,
    /// `Init`, `Heartbeat`, `InternString` or `StringInterned` frame fell
    /// through to `Rejected(InvalidTag)` while `HostDecoder` (which dispatches
    /// on the frame-kind byte) reported `Accepted(<that kind>)`. The parity
    /// contract only held because `default_corpus` happened to contain just
    /// Error/Hello frames — any future corpus entry with a different kind
    /// would have produced a false divergence.
    ///
    /// Now this mirrors the same kind dispatch a real host does: read the
    /// frame-kind byte and call the matching `Frame::from_*_bytes` decoder.
    /// Header faults (bad magic, wrong version, unknown kind) collapse to
    /// `InvalidTag` on both sides — which is what the two `Result` and
    /// `Option` return types unify to here.
    #[must_use]
    pub fn decode(bytes: &[u8]) -> Rejection {
        // Fail-closed on a truncated header, matching `HostDecoder`.
        if bytes.len() < 6 {
            return Rejection::Rejected(WireErrorKind::Truncated);
        }
        let kind_byte = bytes[5];
        match kind_byte {
            flux_ir_serde::FRAME_HELLO => match Frame::from_hello_bytes(bytes) {
                Some(f) => Rejection::Accepted(f.kind),
                None => Rejection::Rejected(WireErrorKind::InvalidTag),
            },
            flux_ir_serde::FRAME_INIT => match Frame::from_init_bytes(bytes) {
                Ok(_) => Rejection::Accepted(FrameKind::Init),
                Err(e) => Rejection::Rejected(WireErrorKind::from(&e)),
            },
            flux_ir_serde::FRAME_ERROR => match Frame::from_error_bytes(bytes) {
                Ok(f) => Rejection::Accepted(f.kind),
                Err(e) => Rejection::Rejected(WireErrorKind::from(&e)),
            },
            flux_ir_serde::FRAME_DELTA => match Frame::from_delta_bytes(bytes) {
                Ok(_) => Rejection::Accepted(FrameKind::Delta),
                Err(e) => Rejection::Rejected(WireErrorKind::from(&e)),
            },
            flux_ir_serde::FRAME_HEARTBEAT => match Frame::from_heartbeat_bytes(bytes) {
                Some(f) => Rejection::Accepted(f.kind),
                None => Rejection::Rejected(WireErrorKind::InvalidTag),
            },
            flux_ir_serde::FRAME_INTERN_STRING => match Frame::from_intern_string_bytes(bytes) {
                Some(f) => Rejection::Accepted(f.kind),
                None => Rejection::Rejected(WireErrorKind::InvalidTag),
            },
            flux_ir_serde::FRAME_STRING_INTERNED => {
                match Frame::from_string_interned_bytes(bytes) {
                    Some(f) => Rejection::Accepted(f.kind),
                    None => Rejection::Rejected(WireErrorKind::InvalidTag),
                }
            }
            _ => Rejection::Rejected(WireErrorKind::InvalidTag),
        }
    }
}

/// The modeled host decoder: the fail-closed contract both Swift/Kotlin
/// `FrameDeserializer`s must honor.
///
/// It mirrors the real header check in `read_frame_type` (magic → version →
/// kind) and rejects before field decode. Because the production decoders live
/// in the host apps, this model is the testable specification of their behavior;
/// the Rust [`ReferenceDecoder`] is the cross-checked source of truth.
#[derive(Debug)]
pub struct HostDecoder;

impl HostDecoder {
    /// Decodes `bytes` per the host reject contract: a 6-byte header with the
    /// right magic and the current `PROTOCOL_VERSION`, otherwise a typed reject.
    #[must_use]
    pub fn decode(bytes: &[u8]) -> Rejection {
        if bytes.len() < 6 {
            return Rejection::Rejected(WireErrorKind::Truncated);
        }
        let Some(magic_bytes) = bytes.first_chunk::<4>() else {
            return Rejection::Rejected(WireErrorKind::InvalidTag);
        };
        let magic = u32::from_le_bytes(*magic_bytes);
        if magic != MAGIC {
            return Rejection::Rejected(WireErrorKind::InvalidTag);
        }
        // Version mismatch (e.g. a v1 frame hitting a v2 host) must reject
        // fail-closed — never mis-decode. This is the FLUX-083 path.
        if bytes[4] != PROTOCOL_VERSION {
            return Rejection::Rejected(WireErrorKind::InvalidTag);
        }
        let kind = match bytes[5] {
            flux_ir_serde::FRAME_HELLO => Some(FrameKind::Hello),
            flux_ir_serde::FRAME_INIT => Some(FrameKind::Init),
            flux_ir_serde::FRAME_ERROR => Some(FrameKind::Error),
            flux_ir_serde::FRAME_DELTA => Some(FrameKind::Delta),
            flux_ir_serde::FRAME_HEARTBEAT => Some(FrameKind::Heartbeat),
            flux_ir_serde::FRAME_INTERN_STRING => Some(FrameKind::InternString),
            flux_ir_serde::FRAME_STRING_INTERNED => Some(FrameKind::StringInterned),
            _ => None,
        };
        match kind {
            Some(kind) => Rejection::Accepted(kind),
            None => Rejection::Rejected(WireErrorKind::InvalidTag),
        }
    }
}
