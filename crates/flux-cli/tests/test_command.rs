//! Integration tests for `flux test` — the headless component-test runner
//! (FLUX-034).
//!
//! Pinned plan row: `docs/issues/FLUX-034-headless-flux-app-test-framework.md`
//! (roadmap §9 Phase 7 — "Testing framework for `.flux` apps: component-level
//! tests that run against the dev VM headlessly"). The row's acceptance
//! criterion: "A sample `.flux` component test asserts a signal updates after
//! a synthetic tap."
//!
//! Every test here exercises the REAL seams: the `.test.flux` fixture goes
//! through the real parse → type-check → lower pipeline, `tap` dispatches the
//! REAL lowered handler bytecode (the same `ClosureIR` bytes the dev server
//! ships on the wire) on the reference VM, and assertions read the real signal
//! cells and the real dev shadow tree. Failure paths live in
//! `flux_test_failure_paths`.

use std::path::PathBuf;
use std::{fs, path::Path};

use flux_cli::{Command, run, run_tests};
use tempfile::TempDir;

mod test_fixtures;

use test_fixtures::COUNTER;

/// The row's acceptance criterion, verbatim: one synthetic tap on the button
/// updates `count` from 0 to 1, asserted through the real CLI runner.
#[test]
fn flux_test_tap_updates_signal_end_to_end() {
    let tmp = TempDir::new().expect("temp dir");
    let root = tmp.path();
    test_fixtures::write_counter(root, 1);

    let summary = run_tests(&[fixture_path(root, "counter")], root).expect("flux test runs");
    assert_eq!(summary.passed, 1, "the acceptance test passes");
    assert_eq!(summary.failed, 0, "nothing fails");
    let outcome = &summary.results[0];
    assert!(outcome.failure.is_none(), "{:?}", outcome.failure);
}

/// `run(Command::Test)` exits cleanly when every test passes.
#[tokio::test]
async fn flux_test_command_is_ok_when_green() {
    let tmp = TempDir::new().expect("temp dir");
    let root = tmp.path();
    test_fixtures::write_counter(root, 1);

    run(Command::Test {
        paths: vec![fixture_path(root, "counter")],
        root: root.to_path_buf(),
    })
    .await
    .expect("flux test is ok when all component tests pass");
}

/// Repeated taps (`times`) thread cell state through the real VM: 3 taps
/// increment `count` three times.
#[test]
fn flux_test_times_repeats_the_synthetic_tap() {
    let tmp = TempDir::new().expect("temp dir");
    let root = tmp.path();
    test_fixtures::write_counter(root, 3);
    // Overwrite the spec: 3 taps expecting count == 3.
    let spec = serde_json::json!({
        "taps": [{ "node": "Button", "verb": "onPress", "times": 3 }],
        "expect": { "signals": { "count": 3 } }
    });
    fs::write(
        root.join("tests/counter.test.json"),
        serde_json::to_string_pretty(&spec).expect("spec serializes"),
    )
    .expect("spec written");

    let summary = run_tests(&[fixture_path(root, "counter")], root).expect("flux test runs");
    assert_eq!(summary.passed, 1, "three taps yield count == 3");
}

/// View assertions read the real dev shadow tree (`contains` + per-name
/// counts), not pixels.
#[test]
fn flux_test_asserts_the_shadow_tree() {
    let tmp = TempDir::new().expect("temp dir");
    let root = tmp.path();
    test_fixtures::write_counter_source_only(root);
    let spec = serde_json::json!({
        "taps": [{ "node": "Button", "verb": "onPress", "times": 1 }],
        "expect": {
            "signals": { "count": 1 },
            "view": { "contains": ["Column", "Text", "Button"], "count": { "Text": 1 } }
        }
    });
    fs::write(
        root.join("tests/counter.test.json"),
        serde_json::to_string_pretty(&spec).expect("spec serializes"),
    )
    .expect("spec written");

    let summary = run_tests(&[fixture_path(root, "counter")], root).expect("flux test runs");
    assert_eq!(summary.passed, 1, "shadow-tree assertions hold");
}

/// The default discovery rule: `<root>/tests/*.test.flux` with no explicit
/// paths.
#[test]
fn flux_test_discovers_tests_under_root_by_default() {
    let tmp = TempDir::new().expect("temp dir");
    let root = tmp.path();
    test_fixtures::write_counter(root, 1);

    let summary = run_tests(&[], root).expect("flux test runs");
    assert_eq!(summary.passed + summary.failed, 1, "discovered one test");
    assert_eq!(summary.passed, 1);
}

/// String-valued signals compare by resolved text through the real string
/// table.
#[test]
fn flux_test_asserts_string_signals() {
    let tmp = TempDir::new().expect("temp dir");
    let root = tmp.path();
    let source = "\
compo Greeter
    $name: String = \"world\"

    Button text: \"Greet\", onPress: || { name = \"flux\" }
";
    let spec = serde_json::json!({
        "taps": [{ "node": "Button", "verb": "onPress", "times": 1 }],
        "expect": { "signals": { "name": "flux" } }
    });
    write_fixture(root, "greeter", source, &spec);

    let summary = run_tests(&[fixture_path(root, "greeter")], root).expect("flux test runs");
    assert_eq!(
        summary.passed, 1,
        "string signal assertion holds: {:?}",
        summary.results
    );
}

// ── helpers ──────────────────────────────────────────────────────────────────

/// Writes `<stem>.test.flux` + `<stem>.test.json` under `<root>/tests/`.
fn write_fixture(root: &Path, stem: &str, source: &str, spec: &serde_json::Value) {
    let dir = root.join("tests");
    fs::create_dir_all(&dir).expect("tests dir");
    fs::write(dir.join(format!("{stem}.test.flux")), source).expect("source written");
    fs::write(
        dir.join(format!("{stem}.test.json")),
        serde_json::to_string_pretty(spec).expect("spec serializes"),
    )
    .expect("spec written");
}

/// The canonical fixture path for `<stem>`.
fn fixture_path(root: &Path, stem: &str) -> PathBuf {
    root.join("tests").join(format!("{stem}.test.flux"))
}

/// Keep the fixture source import exercised even if a test stops using it.
#[test]
fn fixture_source_is_dream_syntax() {
    assert!(COUNTER.contains("compo Counter"));
}
