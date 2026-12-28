//! FLUX-065 gate: the recorded ADR-0048 verdict is written AND re-verified
//! fail-closed in the same collection run.
//!
//! Pins the row's acceptance criterion — ADR-0048 §Decision, Phase 2 (gate):
//!
//! > Proceed with the full port **only if** … Record the numbers either way;
//! > do not leave this as a half-done TODO.
//!
//! as executed by the collection harness (`scripts/run-perf-harness.sh`,
//! the driver `perf-harness.yml` runs). "Record the numbers" is the
//! [`RecordedVerdict`] artifact (docs: "written and later re-verified
//! fail-closed"); the "do not leave this as a half-done TODO" half means the
//! write is not enough by itself: the freshly written artifact must be
//! replayed through the real fail-closed seam (`ci_ondevice --verify-verdict`)
//! in the same run, so a verdict that no longer follows from its own embedded
//! legs fails the collection gate at write time instead of at some later
//! audit that may never happen.
//!
//! Two tests, two seams:
//! 1. the script seam — the driver must invoke `--write-verdict` and then
//!    `--verify-verdict` on the same artifact path, in that order, with no
//!    `|| true` softening (the script runs under `set -euo pipefail`, so the
//!    bare verify call fails the run on drift);
//! 2. the binary seam — the real `ci_ondevice` example, driven exactly as the
//!    script drives it (argv + exit code): write the verdict from fixture
//!    legs, replay it (exit 0), tamper with the recorded decision, replay
//!    again (exit non-zero).

use std::path::{Path, PathBuf};
use std::process::Command;

fn repo_root() -> PathBuf {
    let mut p = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    p.push("..");
    p.push("..");
    p
}

fn harness_script() -> PathBuf {
    repo_root().join("scripts").join("run-perf-harness.sh")
}

/// Finds the first line in `script` containing `needle` after `from_line`.
fn find_line(script: &str, needle: &str) -> Option<usize> {
    script.lines().position(|line| line.contains(needle))
}

/// THE FLUX-065 acceptance criterion at the script seam: the collection run
/// that persists `adr48-verdict.json` must replay it through the fail-closed
/// `--verify-verdict` seam in the same run. Writing without re-verifying is
/// exactly the "half-done TODO" ADR-0048 forbids: the artifact would be
/// uploaded unvalidated and any later drift between the recorded summary and
/// the embedded legs would surface only if someone remembers to check.
#[test]
fn write_verdict_is_reverified_in_the_same_collection_run() {
    let script = std::fs::read_to_string(harness_script())
        .expect("scripts/run-perf-harness.sh must exist (perf-harness.yml drives it)");

    let write = find_line(&script, "--write-verdict \"$VERDICT_FILE\"")
        .expect("the script must write the recorded verdict (--write-verdict)");
    let verify = find_line(&script, "--verify-verdict \"$VERDICT_FILE\"").expect(
        "the script must re-verify the written artifact in the same run \
             (--verify-verdict) — ADR-0048 §Decision Phase 2 forbids the \
             half-done write-only TODO",
    );
    assert!(
        verify > write,
        "the fail-closed replay must run AFTER the write (write at line {}, \
         verify at line {})",
        write + 1,
        verify + 1,
    );
    let verify_line = script.lines().nth(verify).expect("line just found");
    assert!(
        !verify_line.contains("|| true"),
        "the verify call must stay fail-closed (no `|| true` softening); got: {verify_line}"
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

/// Builds a fixture record file holding the two ADR-0048 legs (the
/// declarative spike 5% slower than the imperative baseline — inside the
/// 10% tolerance and the §3.10 < 3 ms budget), exactly what a
/// physical-device run appends to `host-records.txt`.
fn write_fixture(dir: &Path) -> PathBuf {
    let records = dir.join("host-records.txt");
    std::fs::write(
        &records,
        format!(
            "RENDER_PERF {}\nRENDER_PERF {}\n",
            leg_record("ios-imperative-dev", 0.80),
            leg_record("ios-declarative-dev", 0.84),
        ),
    )
    .expect("fixture records must write");
    records
}

fn run_ci_ondevice(args: &[&str]) -> (Option<i32>, String) {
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

/// The binary seam, driven exactly as the script drives it: `--write-verdict`
/// from a collected record file, then `--verify-verdict` on the artifact.
/// Both exit 0, and the written artifact carries the recorded decision.
#[test]
fn recorded_verdict_write_then_replay_round_trips_through_the_real_binary() {
    let dir = tempfile::tempdir().expect("tempdir");
    let records = write_fixture(dir.path());
    let verdict = dir.path().join("adr48-verdict.json");

    let (code, text) = run_ci_ondevice(&[
        "--adr48-decision",
        "--write-verdict",
        verdict.to_str().expect("utf-8 path"),
        records.to_str().expect("utf-8 path"),
    ]);
    assert_eq!(code, Some(0), "write run must pass; output:\n{text}");
    assert!(
        text.contains("ADR48_VERDICT_WRITTEN"),
        "write run must report the artifact; output:\n{text}"
    );

    let (code, text) =
        run_ci_ondevice(&["--verify-verdict", verdict.to_str().expect("utf-8 path")]);
    assert_eq!(
        code,
        Some(0),
        "the freshly written artifact must re-verify fail-closed; output:\n{text}"
    );
    assert!(
        text.contains("ADR48_VERDICT_VERIFIED"),
        "replay must report verification; output:\n{text}"
    );
}

/// The replay is genuinely fail-closed: a tampered recorded decision (edited
/// to `proceed-with-port` without touching the embedded legs) must exit
/// non-zero — the RED-ON-REVERT doctrine applied to the decision itself.
#[test]
fn tampered_verdict_fails_the_fail_closed_replay() {
    let dir = tempfile::tempdir().expect("tempdir");
    let records = write_fixture(dir.path());
    let verdict = dir.path().join("adr48-verdict.json");

    let (code, text) = run_ci_ondevice(&[
        "--adr48-decision",
        "--write-verdict",
        verdict.to_str().expect("utf-8 path"),
        records.to_str().expect("utf-8 path"),
    ]);
    assert_eq!(code, Some(0), "write run must pass; output:\n{text}");

    // Tamper: claim the opposite decision while keeping the legs (and every
    // recorded number) faithful. The fixture legs pass both conjuncts
    // (p95 0.87ms < 3ms budget, ratio 1.048 <= 1.10 tolerance), so the gate
    // records `proceed-with-port`; flipping it to `ratify-imperative` is the
    // opposite call.
    let raw = std::fs::read_to_string(&verdict).expect("artifact must be readable");
    let tampered = raw.replace("\"proceed-with-port\"", "\"ratify-imperative\"");
    assert_ne!(raw, tampered, "tamper must change the artifact");
    std::fs::write(&verdict, tampered).expect("tampered artifact must write");

    let (code, text) =
        run_ci_ondevice(&["--verify-verdict", verdict.to_str().expect("utf-8 path")]);
    assert_ne!(
        code,
        Some(0),
        "a tampered decision must fail the replay; output:\n{text}"
    );
    assert!(
        text.contains("does not follow from the embedded legs"),
        "the failure must name the decision drift; output:\n{text}"
    );
}
