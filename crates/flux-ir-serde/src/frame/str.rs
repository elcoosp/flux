//! Length-prefixed string / span primitives shared by the frame-type
//! modules — the "str helpers (not exported by wire.rs)" section of the
//! former monolithic `frame.rs` (FLUX-088 split).

use crate::wire::{WireError, Writer};
use flux_syntax::Span;

/// Capacity guard for [`Frame::from_hello_bytes`], which decodes the Hello
/// payload via raw `pos`/`payload` indexing rather than the `Reader` cursor
/// (LANE-D, OOM hardening). A declared `cap_count` that exceeds the remaining
/// bytes cannot be satisfied, so we reject the frame with `None` instead of
/// letting the later `Vec::with_capacity` attempt a giant allocation.
///
/// [`Frame::from_hello_bytes`]: super::Frame::from_hello_bytes
pub(super) fn r_ensure_capacity(
    payload: &[u8],
    pos: usize,
    count: usize,
    _ctx: &'static str,
) -> Option<()> {
    if count > payload.len().saturating_sub(pos) {
        return None;
    }
    Some(())
}

pub(super) fn encode_str(w: &mut Writer, s: &str) {
    // Panicking convenience wrapper. Prefer `try_encode_str` in any code path
    // that must not crash on a user-authored payload >64 KB.
    try_encode_str(w, s).expect("frame.string_len: value exceeds wire length limits");
}

/// Fallible length-prefixed string encoder. See [`Writer::u16_len_checked`]
/// for the length-limit contract.
pub(super) fn try_encode_str(w: &mut Writer, s: &str) -> Result<(), WireError> {
    w.count_prefix(s.len(), "frame.string_len")?;
    w.bytes(s.as_bytes());
    Ok(())
}

/// Reads a length-prefixed UTF-8 string whose length prefix width depends on
/// the frame's protocol version (ADR-0059): v3 uses `u32`, v2 uses `u16`.
///
/// Also used for the `frame.string_len` prefix inside `HelloFrame` and
/// `ErrorFrame` payloads.
pub(super) fn decode_str(r: &[u8], pos: &mut usize, version: u8) -> Result<String, WireError> {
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

pub(super) fn encode_span(w: &mut Writer, span: &Span) {
    w.u32(span.file_id);
    w.u32(span.start);
    w.u32(span.end);
}

pub(super) fn read_u32(r: &[u8], pos: &mut usize, ctx: &'static str) -> Result<u32, WireError> {
    let b = r.get(*pos..*pos + 4).ok_or(WireError::Truncated {
        at: *pos,
        needed: 4,
        context: ctx,
        available: r.len(),
    })?;
    *pos += 4;
    Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}
