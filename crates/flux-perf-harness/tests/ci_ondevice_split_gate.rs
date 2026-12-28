//! FLUX-088 slice gate: `crates/flux-perf-harness/examples/ci_ondevice.rs` is
//! split into single-responsibility modules (argv/main + records + verdict).
//!
//! Plan (docs/issues/FLUX-088-split-oversized-files.md, Solution): "split each
//! file into single-responsibility modules (no `mod.rs` — AGENTS.md §2.1)"
//! with AGENTS.md §1.2 "No files longer than 300 lines." as the cap the
//! FLUX-087 gate enforces. The ledger's 2026-12-27 re-inventory names
//! `ci_ondevice.rs` (306 lines) explicitly as a "split candidate, not
//! allowlist candidate".
//!
//! This gate pins the slice's acceptance criterion end to end:
//! 1. every split module is back under the 300-line cap;
//! 2. none of them is (or becomes) an active `ci-size-gate.allowlist` escape
//!    hatch;
//! 3. the example still runs through the REAL interface — `cargo run` +
//!    argv + exit code: the usage contract on empty argv, and a full
//!    write→verify verdict round trip over fixture legs (the same drive
//!    `scripts/run-perf-harness.sh` performs in CI).

use std::path::PathBuf;
use std::process::Command;

fn repo_root() -> PathBuf {
    let mut p = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    p.push("..");
    p.push("..");
    p
}

fn example_dir() -> PathBuf {
    repo_root()
        .join("crates")
        .join("flux-perf-harness")
        .join("examples")
        .join("ci_ondevice")
}

fn split_modules() -> [PathBuf; 3] {
    [
        example_dir().join("main.rs"),
        example_dir().join("records.rs"),
        example_dir().join("verdict.rs"),
    ]
}

/// FLUX-088 / AGENTS.md §1.2: after the split, every module sits under the
/// same 300-line cap the FLUX-087 gate enforces on every other non-allowlisted
/// file.
#[test]
fn ci_ondevice_modules_are_under_the_300_line_cap() {
    for path in split_modules() {
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("{} must exist: {e}", path.display()));
        let lines = text.lines().count();
        assert!(
            lines <= 300,
            "FLUX-088 gate: {} still has {lines} lines (cap 300)",
            path.display()
        );
    }
}

/// The allowlist flip side: the split must never be re-gated away through the
/// FLUX-087 escape hatch (the ledger's own wording: "split candidates, not
/// allowlist candidates").
#[test]
fn ci_ondevice_modules_are_not_allowlisted() {
    let allowlist =
        std::fs::read_to_string(repo_root().join("scripts").join("ci-size-gate.allowlist"))
            .expect("scripts/ci-size-gate.allowlist must exist");
    let active: Vec<String> = allowlist
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(String::from)
        .collect();
    for path in split_modules() {
        let rel = path
            .strip_prefix(repo_root())
            .expect("example lives under the repo root")
            .to_string_lossy()
            .into_owned();
        assert!(
            !active.iter().any(|l| l.eq_ignore_ascii_case(&rel)),
            "FLUX-088 gate: {rel} must not be an active ci-size-gate.allowlist \
             entry — the fix is the split, not the allowlist"
        );
    }
}

fn run_example(args: &[&str]) -> (Option<i32>, String) {
    let output = Command::new(env!("CARGO"))
        .args([
            "run",
            "-q",
            "-p",
            "flux-perf-harness",
            "--example",
            "ci_ondevice",
            "--",
        ])
        .args(args)
        .env("CARGO_TERM_COLOR", "never")
        .output()
        .expect("ci_ondevice must spawn");
    let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&output.stderr));
    (output.status.code(), text)
}

/// The argv contract survives the split: no files → usage + failure exit.
#[test]
fn usage_contract_survives_the_split() {
    let (code, text) = run_example(&[]);
    assert_eq!(
        code,
        Some(1),
        "empty argv must fail with usage; output:\n{text}"
    );
    assert!(
        text.contains("usage: ci_ondevice"),
        "the usage line must be printed; output:\n{text}"
    );
}

/// A collected iOS leg record in the exact schema the host tests print
/// (kebab-case scenario/kind, `latency` sample key — the schema
/// `on_device_record_contract.rs` pins).
fn leg_record(scenario: &str, latency_ms: f64) -> String {
    let samples = (0..40)
        .map(|i| {
            format!(
                "{{\"latency\":{:.4},\"size\":1}}",
                latency_ms + f64::from(i % 4) * 0.01
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    format!(
        "{{\"scenario\":\"{scenario}\",\"kind\":\"node-mutation\",\"tree_size\":25,\
         \"samples\":[{samples}]}}"
    )
}

/// The full write→verify verdict round trip still works through the split
/// example, driven exactly as `run-perf-harness.sh` drives it.
#[test]
fn verdict_round_trip_still_runs_through_the_split_example() {
    let dir = tempfile::tempdir().expect("tempdir");
    let records = dir.path().join("host-records.txt");
    std::fs::write(
        &records,
        format!(
            "RENDER_PERF {}\nRENDER_PERF {}\n",
            leg_record("ios-imperative-dev", 0.80),
            leg_record("ios-declarative-dev", 0.84),
        ),
    )
    .expect("fixture records must write");
    let verdict = dir.path().join("adr48-verdict.json");

    let (code, text) = run_example(&[
        "--adr48-decision",
        "--write-verdict",
        verdict.to_str().expect("utf-8 path"),
        records.to_str().expect("utf-8 path"),
    ]);
    assert_eq!(code, Some(0), "write run must pass; output:\n{text}");
    assert!(
        text.contains("ADR48_DECISION"),
        "decision line must print; output:\n{text}"
    );
    assert!(
        text.contains("ADR48_VERDICT_WRITTEN"),
        "artifact must be written; output:\n{text}"
    );

    let (code, text) = run_example(&["--verify-verdict", verdict.to_str().expect("utf-8 path")]);
    assert_eq!(
        code,
        Some(0),
        "the artifact must re-verify fail-closed; output:\n{text}"
    );
    assert!(
        text.contains("ADR48_VERDICT_VERIFIED"),
        "replay must report verification; output:\n{text}"
    );
}

/// The §3.10 budget gate half is unchanged too: a busting record fails the
/// run through the same argv surface.
#[test]
fn budget_bust_still_fails_the_gate() {
    let dir = tempfile::tempdir().expect("tempdir");
    let records = dir.path().join("bust.json");
    std::fs::write(&records, leg_record("ios-imperative-dev", 9.0)).expect("fixture must write");
    let (code, text) = run_example(&[records.to_str().expect("utf-8 path")]);
    assert_eq!(
        code,
        Some(1),
        "a busting record must fail the gate; output:\n{text}"
    );
    assert!(
        text.contains("BUDGET EXCEEDED"),
        "the failure must name the exceeded budget; output:\n{text}"
    );
}
