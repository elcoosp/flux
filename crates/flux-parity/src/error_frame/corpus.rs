//! The rejection corpus and the all-frames parity assertion.
//!
//! The corpus pairs labeled raw frames (valid + malformed) with the assertion
//! that drives both decoders over it — the entry point the FLUX-082/083 parity
//! contract is checked through.

use crate::error_frame::decoders::{HostDecoder, ReferenceDecoder};
use flux_ir_serde::{Frame, PROTOCOL_VERSION};

/// A frame in the rejection corpus: a label plus the raw bytes.
#[derive(Clone, Debug)]
pub struct CorpusFrame {
    /// Human-readable description of the frame (used in assertion messages).
    pub label: &'static str,
    /// Raw frame bytes.
    pub bytes: Vec<u8>,
}

/// Builds the canonical rejection corpus: one valid `Error` frame, one valid
/// `Hello` frame, and three malformed variants (bad version, bad magic,
/// truncated). The malformed variants are exactly what FLUX-083 requires all
/// three decoders to reject with a typed error.
#[must_use]
pub fn default_corpus() -> Vec<CorpusFrame> {
    let valid_error = Frame::error(1, "compile failed at L3", None, None).to_bytes();
    let valid_hello = Frame::hello("ios", "iPhone", &[]).to_bytes();
    let mut bad_version = valid_error.clone();
    bad_version[4] = PROTOCOL_VERSION.wrapping_add(1); // future/unknown version
    let mut bad_magic = valid_error.clone();
    bad_magic[0] ^= 0xFF; // corrupt the magic word
    // Header-level truncation: fewer than the 6-byte magic+version+kind header.
    // Both the real Rust decoder and the modeled host decoder must reject this
    // fail-closed (FLUX-083) before any field decode.
    let truncated = valid_error[..4].to_vec();

    let valid_heartbeat = Frame::heartbeat(1).to_bytes();

    vec![
        CorpusFrame {
            label: "valid_error",
            bytes: valid_error,
        },
        CorpusFrame {
            label: "valid_hello",
            bytes: valid_hello,
        },
        CorpusFrame {
            label: "valid_heartbeat",
            bytes: valid_heartbeat,
        },
        CorpusFrame {
            label: "bad_version",
            bytes: bad_version,
        },
        CorpusFrame {
            label: "bad_magic",
            bytes: bad_magic,
        },
        CorpusFrame {
            label: "truncated",
            bytes: truncated,
        },
    ]
}

/// Runs the full corpus through [`ReferenceDecoder`] and [`HostDecoder`] and
/// asserts both produce the same [`Rejection`] for every frame.
///
/// Returns the label of the first diverging frame (with both outcomes rendered)
/// so CI localizes a cross-decoder regression.
///
/// # Errors
///
/// Returns a descriptive message on the first divergence; `Ok(())` when every
/// frame is accepted/rejected identically (the parity contract holds).
pub fn assert_error_frame_parity() -> Result<(), String> {
    let corpus = default_corpus();
    for frame in &corpus {
        let reference = ReferenceDecoder::decode(&frame.bytes);
        let host = HostDecoder::decode(&frame.bytes);
        if reference != host {
            return Err(format!(
                "error-frame parity divergence on `{}`: reference={:?} host={:?}",
                frame.label, reference, host
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error_frame::contract::{Rejection, WireErrorKind};
    use flux_ir_serde::FrameKind;

    #[test]
    fn valid_frames_are_accepted() {
        let corpus = default_corpus();
        for frame in &corpus {
            if frame.label == "valid_error" {
                assert_eq!(
                    HostDecoder::decode(&frame.bytes),
                    Rejection::Accepted(FrameKind::Error),
                    "valid Error frame must be accepted"
                );
            }
            if frame.label == "valid_hello" {
                assert_eq!(
                    HostDecoder::decode(&frame.bytes),
                    Rejection::Accepted(FrameKind::Hello),
                    "valid Hello frame must be accepted"
                );
            }
        }
    }

    #[test]
    fn malformed_frames_are_rejected_fail_closed() {
        let corpus = default_corpus();
        for frame in &corpus {
            if frame.label == "bad_version" || frame.label == "bad_magic" {
                assert_eq!(
                    HostDecoder::decode(&frame.bytes),
                    Rejection::Rejected(WireErrorKind::InvalidTag),
                    "frame `{}` must reject with InvalidTag",
                    frame.label
                );
            }
            if frame.label == "truncated" {
                assert_eq!(
                    HostDecoder::decode(&frame.bytes),
                    Rejection::Rejected(WireErrorKind::Truncated),
                    "truncated frame must reject with Truncated"
                );
            }
        }
    }

    #[test]
    fn reference_and_host_decoders_agree() {
        assert_error_frame_parity().expect("reference and host decoders must agree on the corpus");
    }
}
