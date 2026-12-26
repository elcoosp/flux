//! T-507 exit gate: the three-decoder wire-fixture gate must fail closed.
//!
//! Pins the playbook line (docs/roadmaps/
//! flux-production-readiness-agent-fix-instructions.md, §T-507):
//!
//! > `fixtures/wire/` has the three .bin files and the three-decoder gate
//! > runs without skips.
//!
//! The gate (`scripts/wire-fixtures-gate.sh`) runs the SAME `fixtures/wire`
//! binaries through all three host decoders (Rust `flux-ir-serde`, Kotlin
//! `FrameDeserializer`, Swift `FrameDeserializer`). These tests exercise the
//! real script interface — `bash` + argv + exit code — with each decoder
//! toolchain probe pinned (via the `FLUX_GATE_*` overrides) to a path that
//! cannot exist, so the fail-closed decision is verified deterministically on
//! any machine without spawning the heavy native suites. The
//! `release-gate.yml` `wire-fixture-gate` job runs the same script for real
//! with all three toolchains present and `--require-all`.

use std::path::PathBuf;
use std::process::Command;

fn gate_script() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../scripts/wire-fixtures-gate.sh")
}

fn run_gate(args: &[&str]) -> (Option<i32>, String) {
    let output = Command::new("bash")
        .arg(gate_script())
        .args(args)
        .env("FLUX_GATE_CARGO", "/nonexistent/cargo")
        .env("FLUX_GATE_GRADLE", "/nonexistent/gradlew")
        .env("FLUX_GATE_XCODEBUILD", "/nonexistent/xcodebuild")
        .output()
        .expect("gate script must spawn");
    let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&output.stderr));
    (output.status.code(), text)
}

/// THE T-507 acceptance criterion: in `--require-all` mode a decoder leg that
/// did not run fails the gate — a skip is never silently swallowed. This is
/// the contract the `release-gate.yml` `wire-fixture-gate` job relies on when
/// it runs the gate with all three toolchains: any environment drift that
/// hides one of them must red the release gate instead of reporting a green
/// "PASS (all available decoders agree)".
#[test]
fn require_all_fails_closed_when_a_decoder_leg_cannot_run() {
    let (code, text) = run_gate(&["--require-all"]);
    assert_eq!(
        code,
        Some(1),
        "--require-all must exit 1 when a decoder leg cannot run; output:\n{text}"
    );
    for leg in ["Rust", "Kotlin", "Swift"] {
        assert!(
            text.contains(leg),
            "--require-all failure must name the non-running leg '{leg}'; output:\n{text}"
        );
    }
    assert!(
        text.contains("did not run"),
        "--require-all failure must explain that legs did not run; output:\n{text}"
    );
}

/// The minimal-runner contract is preserved: without `--require-all`, a
/// machine with no native toolchains still exits 0 (the documented SKIP
/// behavior) so a stripped-down CI box keeps catching drift in the decoders
/// it *can* run.
#[test]
fn default_mode_still_tolerates_missing_toolchains() {
    let (code, text) = run_gate(&[]);
    assert_eq!(
        code,
        Some(0),
        "default mode must stay skip-tolerant for minimal runners; output:\n{text}"
    );
    assert!(
        text.contains("no native toolchain available"),
        "default mode must report the no-toolchain skip; output:\n{text}"
    );
}

/// An unknown argument must be rejected outright (exit 2) rather than
/// silently ignored — the CI job passes `--require-all` by name, and a typo
/// would otherwise downgrade the gate to skip-tolerant mode unnoticed.
#[test]
fn unknown_argument_is_rejected() {
    let (code, _text) = run_gate(&["--require.al"]);
    assert_eq!(
        code,
        Some(2),
        "an unknown flag must exit 2, not fall back to default mode"
    );
}
