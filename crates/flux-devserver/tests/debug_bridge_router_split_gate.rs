//! FLUX-088 slice gate: `crates/flux-devserver/src/debug_bridge/router.rs` is
//! split into single-responsibility modules (routing core + accept loop).
//!
//! Plan (docs/issues/FLUX-088-split-oversized-files.md, Solution): "split each
//! file into single-responsibility modules (no `mod.rs` — AGENTS.md §2.1)"
//! with AGENTS.md §1.2 "No files longer than 300 lines." as the cap the
//! FLUX-087 gate enforces.
//!
//! This gate pins the slice's acceptance criterion end to end:
//! 1. the split file is back under the 300-line cap (and the extracted
//!    accept-loop module too);
//! 2. neither file is (or becomes) an active `ci-size-gate.allowlist` escape
//!    hatch — the fix is the split, not the allowlist;
//! 3. the routing behavior is unchanged through the real seam — the public
//!    crate-root re-exports still resolve, and a `DevToolsRouter` built from
//!    a default [`SourceMap`] still fans enriched telemetry out to
//!    subscribers and forwards `DebugCommand`s to the host channel, the exact
//!    contract `server.rs` drives via `serve_devtools`.

use std::path::PathBuf;

use flux_devserver::{DEFAULT_DEVTOOLS_PORT, DevToolsRouter, SourceMap};
use flux_ir_serde::TelemetryEvent;

fn repo_root() -> PathBuf {
    let mut p = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    p.push("..");
    p.push("..");
    p
}

fn allowlist() -> String {
    std::fs::read_to_string(repo_root().join("scripts").join("ci-size-gate.allowlist"))
        .expect("scripts/ci-size-gate.allowlist must exist")
}

fn is_allowlisted(path: &str) -> bool {
    allowlist()
        .lines()
        .any(|line| line.trim().eq_ignore_ascii_case(path))
}

fn line_count(rel: &str) -> usize {
    let path = repo_root().join(rel);
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("{rel} must exist in the flux-devserver crate: {e}"));
    text.lines().count()
}

/// FLUX-088 / AGENTS.md §1.2: after the split, both halves sit under the same
/// 300-line cap the FLUX-087 gate enforces on every other non-allowlisted
/// file.
#[test]
fn router_split_modules_are_under_the_300_line_cap() {
    for rel in [
        "crates/flux-devserver/src/debug_bridge/router.rs",
        "crates/flux-devserver/src/debug_bridge/serve.rs",
    ] {
        let lines = line_count(rel);
        assert!(
            lines <= 300,
            "FLUX-088 gate: {rel} still has {lines} lines (cap 300) — \
             split it into single-responsibility modules"
        );
    }
}

/// The allowlist flip side: a split must never be re-gated away through the
/// FLUX-087 escape hatch.
#[test]
fn split_files_are_not_allowlisted() {
    for rel in [
        "crates/flux-devserver/src/debug_bridge/router.rs",
        "crates/flux-devserver/src/debug_bridge/serve.rs",
    ] {
        assert!(
            !is_allowlisted(rel),
            "FLUX-088 gate: {rel} must not be an active ci-size-gate.allowlist \
             entry — the fix is the split, not the allowlist"
        );
    }
}

/// The module seam stays public: the crate-root re-exports that `server.rs`,
/// `config.rs` and the DevTools UI rely on still resolve, including the
/// default DevTools port constant (spec §4.1).
#[test]
fn crate_root_seam_still_exports_the_bridge_vocabulary() {
    assert_eq!(DEFAULT_DEVTOOLS_PORT, 7333);
    let _core: fn(
        flux_devserver::SourceMap,
        tokio::sync::mpsc::Sender<flux_ir_serde::DebugCommandFrame>,
    ) -> DevToolsRouter = DevToolsRouter::new;
}

/// Routing behavior is unchanged: telemetry routed through a default
/// `SourceMap` reaches a subscriber as an enriched event and is replayed to
/// later subscribers (snapshot-on-connect, FLUX-039); a `DebugCommand` is
/// forwarded to the host channel, and one to a dead host reports `false`.
#[test]
fn routing_core_fans_out_and_forwards_through_the_real_seam() {
    let (host_tx, mut host_rx) = tokio::sync::mpsc::channel(4);
    let mut router = DevToolsRouter::new(SourceMap::default(), host_tx);
    let mut sub = router.subscribe_devtools();

    let reached =
        router.route_telemetry(&TelemetryEvent::perf_record("{\"k\":1}".to_string()), None);
    assert_eq!(reached, 1, "the sole subscriber must be reached");

    let batch = router.replay_last();
    assert_eq!(batch.len(), 1, "snapshot-on-connect must cache the batch");

    let forwarded = router.route_command(flux_ir_serde::DebugCommandFrame::new(
        7,
        flux_ir_serde::DebugCommand::Pause,
    ));
    assert!(forwarded, "a live host channel must accept the command");
    let relayed = host_rx.try_recv().expect("the host channel must carry it");
    assert_eq!(
        relayed.command_id, 7,
        "the echo command_id must travel with the frame (FLUX-062)"
    );
    assert_eq!(relayed.command, flux_ir_serde::DebugCommand::Pause);

    drop(host_rx);
    let dead = DevToolsRouter::new(SourceMap::default(), tokio::sync::mpsc::channel(1).0);
    assert!(
        !dead.route_command(flux_ir_serde::DebugCommandFrame::new(
            8,
            flux_ir_serde::DebugCommand::Resume,
        )),
        "a dropped host channel must report the command as not forwarded"
    );
    let _ = sub.try_recv().expect("subscriber must receive the event");
}
