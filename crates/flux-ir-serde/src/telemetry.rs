//! DevTools bidirectional telemetry wire codec (ADR-0039, Appendix D §D.12).
//!
//! Three frame kinds extend the protocol:
//! - `Telemetry` (`0x10`, Host → Server): a batch of [`TelemetryEvent`]s
//!   streaming debug state out of the host VM / signal graph / reconciler —
//!   and the same layout carrying server-enriched events
//!   ([`EnrichedTelemetryEvent`]) back to the DevTools client.
//! - `DebugCommand` (`0x11`, Server → Host): a single control command
//!   (`Pause`, `Resume`, `Step`, `SetBreakpoint`, …) driving VM execution.
//! - `HostAnnounce` (`0x12`, Server → DevTools): the host identity
//!   (`platform`, `device`, advertised capabilities) the DevTools UI shows
//!   for the device being debugged.
//!
//! All reuse the shared `MAGIC`/`PROTOCOL_VERSION` header and the
//! `encode_value`/`decode_value` primitives from [`crate::wire`], so the bytes
//! stay byte-compatible with the Swift/Kotlin production decoders' conventions
//! (ADR-0039). All integers are little-endian.
//!
//! This module is intentionally isolated from `frame.rs`: it owns the
//! DevTools-specific unions and does not touch the existing `Hello`/`Init`/
//! `Delta`/`Error`/`Heartbeat` construction API.
//!
//! # Module layout (FLUX-088 split of the former 1416-line `telemetry.rs`)
//!
//! One single-responsibility module per frame family, plus a shared core;
//! this file keeps only the frame-level vocabulary (the `FRAME_*` kind bytes,
//! the [`Rect`] value type, the [`Registers`] alias) and the re-exports that
//! make the split invisible to every consumer (`pub use telemetry::{...}` in
//! `lib.rs`, the `telemetry_frame`/`debug_command`/`host_announce` fuzz
//! targets, …):
//!
//! - [`core`] — shared encode/decode primitives ([`Rect`], optional-span and
//!   length-prefixed-string helpers).
//! - [`event`] / [`event_codec`] — the raw [`TelemetryEvent`] union and its
//!   length-prefixed wire codec.
//! - [`frame`] — the `0x10` batch containers ([`TelemetryFrame`],
//!   [`EnrichedTelemetryFrame`]).
//! - [`host_announce`] — the `0x12` device-identity frame
//!   ([`HostAnnounceFrame`]).
//! - [`debug_command`] — the `0x11` control frame ([`DebugCommand`],
//!   [`DebugCommandFrame`]).
//! - [`enriched`] / [`enriched_codec`] — the span-enriched event union
//!   ([`EnrichedTelemetryEvent`]) and its codec.
//! - [`enrich`] — the raw → enriched re-wrapping helpers
//!   ([`enrich_telemetry`], [`enrich_with_span`]).
//! - [`tests`] — the moved unit tests; round-trip + conformance suites remain
//!   in `crates/flux-ir-serde/tests/`.

mod core;
mod debug_command;
mod enrich;
mod enriched;
mod enriched_codec;
mod event;
mod event_codec;
mod frame;
mod host_announce;
#[cfg(test)]
mod tests;

// --- Public API (unchanged from the pre-split surface) ----------------------
pub use debug_command::{DebugCommand, DebugCommandFrame};
pub use enrich::{enrich_telemetry, enrich_with_span};
pub use enriched::EnrichedTelemetryEvent;
pub use event::TelemetryEvent;
pub use frame::{EnrichedTelemetryFrame, TelemetryFrame};
pub use host_announce::HostAnnounceFrame;

pub use core::Rect;
use flux_syntax::Value;

/// `frame_type` byte for the `Telemetry` frame (Host → Server), Appendix D §D.12.
pub const FRAME_TELEMETRY: u8 = 0x10;
/// `frame_type` byte for the `DebugCommand` frame (Server → Host), Appendix D §D.12.
pub const FRAME_DEBUG_COMMAND: u8 = 0x11;
/// `frame_type` byte for the `HostAnnounce` frame (Server → DevTools), Appendix
/// D §D.12. Carries the host identity the dev server learned during the `Hello`
/// handshake so the DevTools UI can show *which* device is being debugged
/// (e.g. an iOS Simulator vs an Android phone).
pub const FRAME_HOST_ANNOUNCE: u8 = 0x12;

/// The 16 VM registers (r0–r15) captured in a [`TelemetryEvent::VmStep`].
///
/// Boxed so the `VmStep` variant does not dominate the `TelemetryEvent` enum's
/// size (clippy `large_enum_variant`).
pub type Registers = Box<[Value; 16]>;
