//! FLUX-088 slice gate: `crates/flux-devtools-ui/src/state.rs` is split into
//! single-responsibility modules (façade + per-responsibility siblings).
//!
//! Plan row: `docs/issues/FLUX-088-split-oversized-files.md` — the oversized
//! table's high-priority entries are exhausted (slices 1–14), and
//! `state.rs` (1160 lines) is the largest remaining oversized file in the
//! workspace: the FLUX-061 multi-device session map, the FLUX-059 perf-record
//! store, the FLUX-060 log/network inspectors and the FLUX-062 scrub/pane
//! toggles all concentrate in one module. The cap is AGENTS.md §1.2 "No files
//! longer than 300 lines", enforced repo-wide by `scripts/ci-size-gate.sh`
//! (FLUX-087); the Solution requires *"removing one entry from FLUX-087's
//! allowlist per landed split"* — so this gate pins both the cap and the
//! allowlist re-arm, mirroring the Rust-side gate at
//! `crates/flux-ir/tests/lower_split_gate.rs`.
//!
//! The last test pins the public seam through the split: the full state-machine
//! vocabulary stays reachable at `flux_devtools_ui::state::` and a real
//! announce → ingest → scrub → inspect round trip behaves identically.

use std::path::PathBuf;

fn repo_root() -> PathBuf {
    let mut p = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    p.push("..");
    p.push("..");
    p
}

fn allowlist_path() -> PathBuf {
    repo_root().join("scripts").join("ci-size-gate.allowlist")
}

fn state_rs_path() -> PathBuf {
    repo_root()
        .join("crates")
        .join("flux-devtools-ui")
        .join("src")
        .join("state.rs")
}

/// FLUX-088 / AGENTS.md §1.2: after the split, `state.rs` is the DevTools state
/// façade (`VmState`, the `DevToolsState` struct + constructor, the scrub/signal
/// accessors and the module map) and must sit under the same 300-line cap the
/// FLUX-087 gate enforces on every other non-allowlisted file.
#[test]
fn state_rs_is_under_the_300_line_cap() {
    let text = std::fs::read_to_string(state_rs_path())
        .expect("src/state.rs must exist in flux-devtools-ui");
    let lines = text.lines().count();
    assert!(
        lines <= 300,
        "FLUX-088 gate: src/state.rs still has {lines} lines (cap 300) — \
         split it into single-responsibility modules instead of allowlisting it"
    );
}

/// FLUX-088 slice contract: the split file must not remain (or return) as an
/// active allowlist escape hatch — the fix is the split, not the exemption.
#[test]
fn state_rs_is_not_an_active_allowlist_entry() {
    let allowlist = std::fs::read_to_string(allowlist_path())
        .expect("scripts/ci-size-gate.allowlist must exist");
    let active: Vec<&str> = allowlist
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .collect();
    let entry = "crates/flux-devtools-ui/src/state.rs";
    assert!(
        !active.contains(&entry),
        "FLUX-088 gate: {entry} is exempt in scripts/ci-size-gate.allowlist — \
         fix the file (split it) instead of allowlisting it"
    );
}

/// The split keeps the public seam intact: the whole state-machine vocabulary
/// stays reachable at `flux_devtools_ui::state::`, and a real round trip —
/// announce two hosts, ingest telemetry, scrub the timeline, inspect logs,
/// network exchanges and perf records — behaves identically through the split
/// modules (the FLUX-061 sessions, FLUX-059 perf store, FLUX-060 inspectors and
/// FLUX-062 scrub state all keep their contracts).
#[test]
fn state_machine_round_trip_is_unchanged_through_the_split() {
    use flux_devtools_ui::state::{
        DevToolsState, DeviceSession, HostInfo, HostKey, PaneTarget, PaneTargetSet, VmState,
    };
    use flux_ir_serde::EnrichedTelemetryEvent;
    use flux_syntax::Value;

    let _coverage: fn(&HostInfo) -> HostKey = HostKey::from_host;
    let _panes: PaneTargetSet = PaneTargetSet::all_visible();
    let session = DeviceSession::new(HostInfo {
        platform: "ios".into(),
        device: "iPhone17,1".into(),
        capabilities: Vec::new(),
    });
    let _empty_view: VmState = session.vm_state();

    fn step(offset: u32) -> EnrichedTelemetryEvent {
        EnrichedTelemetryEvent::VmStep {
            bytecode_offset: offset,
            opcode: 0x03,
            registers: Box::new(std::array::from_fn(|_| Value::Null)),
            gas_remaining: 10,
            source_span: None,
        }
    }

    let state = DevToolsState::new();
    state.set_host(HostInfo {
        platform: "ios".into(),
        device: "iPhone17,1".into(),
        capabilities: Vec::new(),
    });
    state.handle_telemetry(step(4));
    state.handle_telemetry(step(8));

    // The timeline + VM view route through the effective (announced) session.
    assert_eq!(state.timeline_len(), 2);
    assert_eq!(state.vm_state().bytecode_offset, Some(8));
    // Scrubbing reconstructs the past from the session checkpoints (FLUX-062).
    let at_zero = state.state_at(0).expect("index 0 present");
    assert_eq!(at_zero.bytecode_offset, Some(4));
    assert!(state.state_at(2).is_none());

    // A second announcement creates an independent session (FLUX-061).
    state.set_host(HostInfo {
        platform: "android".into(),
        device: "Pixel 8".into(),
        capabilities: Vec::new(),
    });
    state.handle_telemetry(step(20));
    assert_eq!(state.host_keys().len(), 2);
    let android = state
        .session_state(&HostKey {
            id: None,
            platform: "android".into(),
            device: "Pixel 8".into(),
        })
        .expect("android session present");
    assert_eq!(android.timeline_len(), 1);

    // Pane toggles and log/network/perf inspectors keep their contracts.
    assert!(!state.toggle_pane(PaneTarget::Network));
    assert!(state.is_pane_visible(PaneTarget::Logs));
    state.ingest_log(flux_devtools_ui::time_travel::LogEntry::new(
        flux_devtools_ui::time_travel::LogLevel::Error,
        "flux-host",
        "boom",
    ));
    assert_eq!(state.log_snapshot().len(), 1);
    state.ingest_network_request(1, "GET".into(), "https://api.example.com".into(), None, 14);
    state.ingest_network_response(1, 200, 42, None, 1);
    let net = state.network_snapshot();
    assert_eq!(net.len(), 1);
    assert_eq!(net[0].status_code, Some(200));
    assert_eq!(state.perf_record_count(), 0);
}
