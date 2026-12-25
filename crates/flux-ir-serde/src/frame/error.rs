//! `Error` frame (Appendix D §D.12.3) — D.12 header shape with `seq` at
//! offset 6, the human-readable message, the cited `Span` and the
//! ADR-0057 server-computed source excerpt. FLUX-088 split of former
//! `frame.rs`.

use super::core::{read_frame_type, write_magic_version};
use super::str::{encode_span, encode_str};
use super::{Frame, FrameKind, PROTOCOL_VERSION};
use crate::wire::{Reader, WireError, Writer};
use flux_syntax::{FileId, SourceExcerpt, Span};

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
