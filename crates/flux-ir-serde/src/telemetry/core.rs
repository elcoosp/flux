//! Shared telemetry encode/decode primitives (FLUX-088 split of former
//! `telemetry.rs`).
//!
//! One place for the value types and length-prefixed helpers every telemetry
//! frame family needs: the [`Rect`] layout value, the optional-`Span`
//! pair (present byte + span), and the little-endian `u16`-prefixed UTF-8
//! string codec. Frame-family modules ([`super`]) call into these; nothing
//! here is reachable from outside the `telemetry` tree.

use crate::wire::{Reader, WireError, Writer, decode_span, encode_span};
use flux_syntax::Span;

/// A single axis-aligned rectangle in layout space (device points).
///
/// Mirrors the `CGRect`/`Rect` the reconciler reports; kept as a plain value so
/// it serializes without a dependency on the platform geometry types.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    /// Left edge (x origin).
    pub x: f64,
    /// Top edge (y origin).
    pub y: f64,
    /// Width.
    pub width: f64,
    /// Height.
    pub height: f64,
}

impl Rect {
    /// Encodes the rect as four little-endian `f64` fields.
    pub(crate) fn encode(w: &mut Writer, rect: &Rect) {
        w.u64(rect.x.to_bits());
        w.u64(rect.y.to_bits());
        w.u64(rect.width.to_bits());
        w.u64(rect.height.to_bits());
    }

    pub(crate) fn decode(r: &mut Reader<'_>) -> Result<Rect, WireError> {
        let x = f64::from_bits(r.u64("rect.x")?);
        let y = f64::from_bits(r.u64("rect.y")?);
        let width = f64::from_bits(r.u64("rect.width")?);
        let height = f64::from_bits(r.u64("rect.height")?);
        Ok(Rect {
            x,
            y,
            width,
            height,
        })
    }
}

/// Encodes an optional source `Span` as a present byte followed by the span.
pub(crate) fn encode_optional_span(w: &mut Writer, span: Option<Span>) {
    match span {
        Some(span) => {
            w.u8(1);
            encode_span(w, &span);
        }
        None => w.u8(0),
    }
}

/// Decodes an optional source `Span`.
pub(crate) fn decode_optional_span(r: &mut Reader<'_>) -> Result<Option<Span>, WireError> {
    match r.u8("event.span.present")? {
        0 => Ok(None),
        _ => Ok(Some(decode_span(r)?)),
    }
}

/// Length-prefixed UTF-8 string encoder (little-endian `u16` length).
pub(crate) fn encode_str(w: &mut Writer, s: &str) {
    w.u16_len(s.len(), "telemetry.string_len");
    w.bytes(s.as_bytes());
}

/// Length-prefixed UTF-8 string decoder (little-endian `u16` length).
pub(crate) fn decode_str(r: &mut Reader<'_>, ctx: &'static str) -> Result<String, WireError> {
    let len = r.u16(ctx)?.into();
    let raw = r.bytes(len, ctx)?;
    std::str::from_utf8(raw)
        .map(str::to_owned)
        .map_err(|_| WireError::InvalidUtf8 {
            context: ctx,
            at: 0,
        })
}
