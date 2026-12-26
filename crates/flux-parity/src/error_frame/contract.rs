//! The decoder-neutral rejection contract types.
//!
//! [`Rejection`] is the outcome both decoders report for every frame;
//! [`WireErrorKind`] is the host-neutral summary of a [`WireError`] that lets
//! decoders written against different error types be compared on their
//! discriminant plus the load-bearing `context` / `tag` fields.

use flux_ir_serde::WireError;

/// The decoded outcome of feeding bytes to a frame decoder.
///
/// `Accepted` carries the frame kind (for valid frames); `Rejected` carries the
/// typed [`WireError`] reason. Both the Rust reference decoder and the modeled
/// host decoder must produce the *same* outcome for every frame in the corpus —
/// that is the parity contract FLUX-082/083 ratifies.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Rejection {
    /// The frame was accepted and decoded as this frame kind.
    Accepted(flux_ir_serde::FrameKind),
    /// The frame was rejected with a typed `WireError` (fail-closed).
    Rejected(WireErrorKind),
}

/// A host-neutral summary of a [`WireError`], comparable across decoders.
///
/// `WireError` carries byte offsets that differ slightly between decoders; for
/// parity we compare only the *discriminant* and the load-bearing `context` /
/// `tag` fields (enough to localize a cross-platform reject divergence without
/// coupling to exact offsets).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WireErrorKind {
    /// A truncated buffer (header or payload).
    Truncated,
    /// An unknown/invalid tag byte (magic, version, or frame kind).
    InvalidTag,
    /// Invalid UTF-8 in a string field.
    InvalidUtf8,
    /// A malformed handler bytecode blob.
    MalformedBytecode,
    /// A frame whose declared payload exceeds the hard ceiling.
    FrameTooLarge,
    /// The Delta frame's `handler_count` header did not match the decoded count.
    HandlerCountMismatch,
}

impl From<&WireError> for WireErrorKind {
    fn from(e: &WireError) -> Self {
        match e {
            WireError::Truncated { .. } => WireErrorKind::Truncated,
            WireError::InvalidTag { .. } => WireErrorKind::InvalidTag,
            WireError::InvalidUtf8 { .. } => WireErrorKind::InvalidUtf8,
            WireError::MalformedBytecode { .. } => WireErrorKind::MalformedBytecode,
            WireError::FrameTooLarge { .. } => WireErrorKind::FrameTooLarge,
            WireError::HandlerCountMismatch { .. } => WireErrorKind::HandlerCountMismatch,
            // The scaffold for the encode-path refactor (audit H14) adds a
            // typed variant for u16 length overflow. It is an *encode* error;
            // a decoder never produces it. Map it to a decode-neutral kind
            // so the parity harness compiles; a future cross-host corpus
            // should not encounter this on the decode side at all.
            WireError::LengthExceedsU16 { .. } => WireErrorKind::MalformedBytecode,
            // ADR-0059 v3: the wider u32 length prefix is only overflowable
            // at ~4 billion items (unreachable in practice); map to the same
            // decode-neutral kind as its u16 sibling.
            WireError::LengthExceedsU32 { .. } => WireErrorKind::MalformedBytecode,
        }
    }
}
