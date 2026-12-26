//! FLUX-088 slice gate: `crates/flux-ir-serde/src/telemetry.rs` is split into
//! single-responsibility modules (per-frame-type codecs + shared core).
//!
//! Plan row: `docs/issues/FLUX-088-split-oversized-files.md` (Solution) —
//! *"split each file into single-responsibility modules (no `mod.rs` —
//! AGENTS.md §2.1)"*, with AGENTS.md §1.2 "No files longer than 300 lines" as
//! the cap the FLUX-087 gate enforces and the allowlist header's flip side:
//! "Do NOT add new paths here to silence the gate — fix the file instead."
//! `telemetry.rs` is on the original FLUX-088 list (1416 lines, "wire codec"
//! bug-density family) and its own module docs say it "owns the
//! DevTools-specific unions" — four frame families that belong in separate
//! modules, mirroring the slice-1 `frame.rs` split.
//!
//! This gate pins the slice's acceptance criterion end to end:
//!
//! 1. the split file is back under the 300-line cap;
//! 2. it is no longer an active `ci-size-gate.allowlist` escape hatch;
//! 3. the public wire contract is unchanged through the real seam — every
//!    telemetry symbol stays reachable from the crate root (`lib.rs`'s
//!    `pub use telemetry::{...}` re-export), and the `0x12 HostAnnounce`
//!    frame (the one telemetry family `telemetry_round_trip.rs` does not
//!    cover) still round-trips byte-identically against its fuzz-target
//!    seam (`fuzz/fuzz_targets/host_announce.rs`).

use std::path::PathBuf;

use flux_ir_serde::{
    DebugCommand, DebugCommandFrame, EnrichedTelemetryEvent, EnrichedTelemetryFrame,
    FRAME_DEBUG_COMMAND, FRAME_TELEMETRY, HostAnnounceFrame, MAGIC, PROTOCOL_VERSION, Rect,
    Registers, TelemetryEvent, TelemetryFrame,
};

fn repo_root() -> PathBuf {
    let mut p = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    p.push("..");
    p.push("..");
    p
}

fn allowlist_path() -> PathBuf {
    repo_root().join("scripts").join("ci-size-gate.allowlist")
}

fn telemetry_source_path() -> PathBuf {
    let mut p = repo_root();
    p.push("crates");
    p.push("flux-ir-serde");
    p.push("src");
    p.push("telemetry.rs");
    p
}

/// FLUX-088 / AGENTS.md §1.2: after the split, `telemetry.rs` is the frame
/// vocabulary + re-export facade and must sit under the same 300-line cap the
/// FLUX-087 gate enforces on every other non-allowlisted file.
#[test]
fn telemetry_module_is_under_the_300_line_cap() {
    let text = std::fs::read_to_string(telemetry_source_path())
        .expect("src/telemetry.rs must exist in the flux-ir-serde crate");
    let lines = text.lines().count();
    assert!(
        lines <= 300,
        "FLUX-088 gate: src/telemetry.rs still has {lines} lines (cap 300) — \
         split it into telemetry/ single-responsibility modules"
    );
}

/// FLUX-088: the allowlist is an escape hatch to be *removed* from, not added
/// to. The split removes the seed entry, and this gate fails if anyone ever
/// re-silences the file via the allowlist.
#[test]
fn telemetry_is_not_allowlisted() {
    let text = std::fs::read_to_string(allowlist_path()).expect("allowlist must exist");
    let active = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .any(|line| line == "crates/flux-ir-serde/src/telemetry.rs");
    assert!(
        !active,
        "FLUX-088 gate: crates/flux-ir-serde/src/telemetry.rs is exempt in \
         scripts/ci-size-gate.allowlist — fix the file (split it) instead of \
         allowlisting it"
    );
}

/// The facade contract: every symbol `lib.rs` re-exports from `telemetry`
/// (see `crates/flux-ir-serde/src/lib.rs`) stays reachable from the crate
/// root after the split. A split that renamed or dropped a re-export would
/// break every downstream consumer (`flux-devserver`, `flux-devtools-ui`,
/// the `telemetry_frame`/`debug_command`/`host_announce` fuzz targets).
#[test]
fn telemetry_public_surface_is_unchanged() {
    // Constructors resolve (types are imported at the top of this file).
    let _command = DebugCommandFrame::new(1, DebugCommand::Pause);
    let _event = TelemetryEvent::perf_record("{}");
    let _rect = Rect {
        x: 0.0,
        y: 0.0,
        width: 1.0,
        height: 1.0,
    };
    // The frame-type vocabulary constants keep their wire values (§D.12).
    // (`FRAME_HOST_ANNOUNCE` is crate-internal — the split must not change
    // which constants the crate root re-exports.)
    assert_eq!(FRAME_TELEMETRY, 0x10);
    assert_eq!(FRAME_DEBUG_COMMAND, 0x11);
    // `Registers` is a public type alias (boxed 16-register snapshot).
    let regs: Registers = Box::new(core::array::from_fn(|_| flux_syntax::Value::Null));
    assert_eq!(regs.len(), 16);
}

/// The `0x12 HostAnnounce` frame round-trips byte-identically through the
/// crate-root surface — the one telemetry frame family the existing
/// `telemetry_round_trip.rs` suite does not cover, exercised here so the
/// split is pinned on all four frame families (0x10 raw, 0x10 enriched,
/// 0x11 command, 0x12 announce).
#[test]
fn host_announce_frame_round_trips_through_the_facade() {
    let frame = HostAnnounceFrame {
        version: PROTOCOL_VERSION,
        platform: "ios".to_string(),
        device: "iPhone 17 Pro".to_string(),
        capabilities: vec![(
            "http".to_string(),
            14,
            vec!["getJson".to_string(), "fetch".to_string()],
        )],
    };
    let bytes = frame.to_bytes();
    // Header: magic(4) version(1) kind(1) — the §D.12 handshake layout the
    // production decoders share. `FRAME_HOST_ANNOUNCE` is crate-internal, so
    // the kind byte is pinned by its normative §D.12 value here.
    assert_eq!(&bytes[..4], &MAGIC.to_le_bytes());
    assert_eq!(bytes[5], 0x12);
    let decoded = HostAnnounceFrame::from_bytes(&bytes).expect("frame decodes");
    assert_eq!(decoded, frame);
}

/// The raw `0x10` frame still round-trips through the facade re-export (the
/// host → server telemetry path).
#[test]
fn telemetry_frame_round_trips_through_the_facade() {
    let frame = TelemetryFrame {
        version: PROTOCOL_VERSION,
        event_count: 1,
        events: vec![TelemetryEvent::perf_record(r#"{"scenario":"x"}"#)],
    };
    let bytes = frame.to_bytes();
    assert_eq!(bytes[5], FRAME_TELEMETRY);
    let decoded = TelemetryFrame::from_bytes(&bytes).expect("frame decodes");
    assert_eq!(decoded, frame);
}

/// The enriched `0x10` frame still round-trips through the facade re-export
/// (the DevTools flamegraph data path, FLUX-059).
#[test]
fn enriched_telemetry_frame_round_trips_through_the_facade() {
    let frame = EnrichedTelemetryFrame {
        version: PROTOCOL_VERSION,
        event_count: 1,
        events: vec![EnrichedTelemetryEvent::PerfRecord {
            json: r#"{"scenario":"ios-imperative-dev"}"#.to_string(),
        }],
    };
    let bytes = frame.to_bytes();
    assert_eq!(bytes[5], FRAME_TELEMETRY);
    let decoded = EnrichedTelemetryFrame::from_bytes(&bytes).expect("frame decodes");
    assert_eq!(decoded, frame);
}

/// The `0x11` command frame still round-trips through the facade re-export
/// (the DevTools → host control path).
#[test]
fn debug_command_frame_round_trips_through_the_facade() {
    let frame = DebugCommandFrame::new(
        7,
        DebugCommand::SetBreakpoint {
            bytecode_offset: 42,
        },
    );
    let bytes = frame.to_bytes();
    assert_eq!(bytes[5], FRAME_DEBUG_COMMAND);
    let decoded = DebugCommandFrame::from_bytes(&bytes).expect("frame decodes");
    assert_eq!(decoded, frame);
}
