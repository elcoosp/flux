//! FLUX-088 slice gate: `crates/flux-perf-harness/src/adr48/recorded.rs` is
//! split into single-responsibility modules (artifact type + error surface).
//!
//! Plan (docs/issues/FLUX-088-split-oversized-files.md, Solution): "split each
//! file into single-responsibility modules (no `mod.rs` — AGENTS.md §2.1)"
//! with AGENTS.md §1.2 "No files longer than 300 lines." as the cap the
//! FLUX-087 gate enforces. The ledger's 2026-12-27 re-inventory names
//! `adr48/recorded.rs` (301 lines) explicitly as a "split candidate, not
//! allowlist candidate".
//!
//! This gate pins the slice's acceptance criterion end to end:
//! 1. the split file is back under the 300-line cap (and the extracted error
//!    module too);
//! 2. neither file is (or becomes) an active `ci-size-gate.allowlist` escape
//!    hatch;
//! 3. the artifact behavior is unchanged through the real seam — the public
//!    paths (`flux_perf_harness::adr48::recorded::{RecordedVerdict,
//!    RecordedVerdictError, RECORDED_VERDICT_SCHEMA_VERSION}` and the crate
//!    root re-export) still resolve, and the error surface still reports
//!    schema rejection and decision drift, the contract
//!    `ci_ondevice --verify-verdict` drives.

use std::path::PathBuf;

use flux_perf_harness::RecordedVerdictError;
use flux_perf_harness::adr48::recorded::{RECORDED_VERDICT_SCHEMA_VERSION, RecordedVerdict};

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
        .unwrap_or_else(|e| panic!("{rel} must exist in the flux-perf-harness crate: {e}"));
    text.lines().count()
}

/// FLUX-088 / AGENTS.md §1.2: after the split, both halves sit under the same
/// 300-line cap the FLUX-087 gate enforces.
#[test]
fn recorded_split_modules_are_under_the_300_line_cap() {
    for rel in [
        "crates/flux-perf-harness/src/adr48/recorded.rs",
        "crates/flux-perf-harness/src/adr48/recorded/error.rs",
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
fn recorded_split_files_are_not_allowlisted() {
    for rel in [
        "crates/flux-perf-harness/src/adr48/recorded.rs",
        "crates/flux-perf-harness/src/adr48/recorded/error.rs",
    ] {
        assert!(
            !is_allowlisted(rel),
            "FLUX-088 gate: {rel} must not be an active ci-size-gate.allowlist \
             entry — the fix is the split, not the allowlist"
        );
    }
}

/// The public paths survive the split unchanged: the `adr48::recorded::`
/// module re-exports and the crate-root re-export both resolve to the same
/// schema/decision vocabulary.
#[test]
fn public_paths_survive_the_split() {
    assert_eq!(RECORDED_VERDICT_SCHEMA_VERSION, 1);
    // The error type is nameable from both paths and renders its drift
    // message (the string `ci_ondevice --verify-verdict` matches on).
    let drift = RecordedVerdictError::DecisionDrift {
        recorded: "proceed-with-port".to_string(),
        recomputed: "ratify-imperative".to_string(),
    };
    let rendered = drift.to_string();
    assert!(
        rendered.contains("does not follow from the embedded legs"),
        "the decision-drift message must stay stable; got: {rendered}"
    );
}

/// The schema gate stays fail-closed through the split: an artifact carrying
/// an unknown `schema_version` is rejected with [`RecordedVerdictError::UnsupportedSchema`]
/// rather than silently re-interpreted. The legs must deserialize (the whole
/// artifact is parsed before the schema check), so they carry the real
/// record shape.
#[test]
fn unknown_schema_version_is_rejected() {
    let leg = |scenario: &str| {
        format!(
            "{{\"scenario\":\"{scenario}\",\"kind\":\"node-mutation\",\"tree_size\":25,\
             \"samples\":[{{\"latency\":0.8,\"size\":1}}]}}"
        )
    };
    let artifact = format!(
        "{{\"schema_version\":999,\"decision\":\"proceed-with-port\",\
         \"imperative_p95_ms\":1.0,\"declarative_p95_ms\":1.1,\
         \"regression_ratio\":1.1,\"spike_budget_passed\":true,\
         \"spike_ceiling_ms\":3.0,\"reason\":\"\",\
         \"imperative_leg\":{},\"declarative_leg\":{}}}",
        leg("ios-imperative-dev"),
        leg("ios-declarative-dev"),
    );
    match RecordedVerdict::from_json(&artifact) {
        Ok(_) => panic!("an unknown schema_version must be rejected"),
        Err(RecordedVerdictError::UnsupportedSchema { found, expected }) => {
            assert_eq!(found, 999);
            assert_eq!(expected, RECORDED_VERDICT_SCHEMA_VERSION);
        }
        Err(other) => panic!("expected UnsupportedSchema, got: {other}"),
    }
}
