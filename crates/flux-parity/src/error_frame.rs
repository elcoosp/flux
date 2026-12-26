//! Error-frame / wire-version rejection parity (FLUX-082, links to FLUX-083).
//!
//! The plan (§2.1 / FLUX-083) requires the three decoders — Rust round-trip,
//! Kotlin `FrameDeserializer`, Swift `FrameDeserializer` — to reject a
//! version-mismatched / malformed frame with a clean, typed `WireError` *before*
//! any field decode, rather than a best-effort partial decode. The `flux-parity`
//! harness cannot execute the Kotlin/Swift decoders, but it can model the
//! host-side rejection contract and assert the Rust reference decoder and a
//! modeled host decoder agree on every frame in a corpus — so a regression that
//! changes *which* frames are rejected (and as what) is caught in CI.
//!
//! The harness builds real frames with [`flux_ir_serde::Frame`] (a valid `Error`
//! frame and a valid `Hello` frame) plus three malformed variants: a wrong
//! protocol version, a bad magic, and a truncated buffer. It then runs each
//! through [`ReferenceDecoder`] (the real Rust decoder) and [`HostDecoder`]
//! (the modeled host reject path) and asserts the two produce byte-compatible
//! [`Rejection`]s. The host model is the contract both production decoders must
//! honor; the Rust reference path is the source of truth the hosts are checked
//! against.
//!
//! Split into single-responsibility modules (FLUX-088 slice 5):
//!
//! * [`contract`] — the decoder-neutral [`Rejection`] / [`WireErrorKind`] result
//!   types the parity contract compares.
//! * [`decoders`] — the two decoders the contract checks: the real Rust
//!   [`ReferenceDecoder`] and the modeled host [`HostDecoder`].
//! * [`corpus`] — the shared frame corpus and the all-frames parity assertion.

mod contract;
mod corpus;
mod decoders;

pub use contract::{Rejection, WireErrorKind};
pub use corpus::{CorpusFrame, assert_error_frame_parity, default_corpus};
pub use decoders::{HostDecoder, ReferenceDecoder};
