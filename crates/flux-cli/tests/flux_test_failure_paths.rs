//! Failure paths for `flux test` (FLUX-034): expectation mismatches exit
//! non-zero through the real `run(Command::Test)` dispatch, and broken
//! fixtures surface actionable errors instead of panics.

use std::fs;
use std::path::Path;

use flux_cli::{Command, run};
use tempfile::TempDir;

mod test_fixtures;

/// An expectation mismatch is a `flux test` failure: the runner reports the
/// offending assertion and `run` returns an error (exit != 0 at the binary).
#[tokio::test]
async fn expectation_mismatch_fails_the_run() {
    let tmp = TempDir::new().expect("temp dir");
    let root = tmp.path();
    test_fixtures::write_counter(root, /* expected */ 2);

    let err = run(Command::Test {
        paths: vec![root.join("tests/counter.test.flux")],
        root: root.to_path_buf(),
    })
    .await
    .expect_err("count == 2 after one tap is a failure");
    assert!(err.to_string().contains("failed"), "{err}");
}

/// A missing companion spec is a clean, actionable error.
#[tokio::test]
async fn missing_spec_file_is_a_clean_error() {
    let tmp = TempDir::new().expect("temp dir");
    let root = tmp.path();
    test_fixtures::write_counter_source_only(root);

    let err = run(Command::Test {
        paths: vec![root.join("tests/counter.test.flux")],
        root: root.to_path_buf(),
    })
    .await
    .expect_err("no companion spec");
    assert!(err.to_string().contains("counter.test.json"), "{err}");
}

/// Malformed spec JSON is a clean error naming the file.
#[tokio::test]
async fn malformed_spec_is_a_clean_error() {
    let tmp = TempDir::new().expect("temp dir");
    let root = tmp.path();
    test_fixtures::write_counter(root, 1);
    fs::write(root.join("tests/counter.test.json"), "{ not json ").expect("spec written");

    let err = run(Command::Test {
        paths: vec![root.join("tests/counter.test.flux")],
        root: root.to_path_buf(),
    })
    .await
    .expect_err("malformed spec");
    assert!(err.to_string().contains("counter.test.json"), "{err}");
}

/// A spec that taps a verb the node does not bind fails with an error naming
/// the node and verb.
#[tokio::test]
async fn tap_on_verbless_node_fails_cleanly() {
    let tmp = TempDir::new().expect("temp dir");
    let root = tmp.path();
    test_fixtures::write_counter_source_only(root);
    let spec = serde_json::json!({
        "taps": [{ "node": "Text", "verb": "onPress", "times": 1 }],
        "expect": { "signals": { "count": 1 } }
    });
    fs::write(root.join("tests/counter.test.json"), spec.to_string()).expect("spec written");

    let err = run(Command::Test {
        paths: vec![root.join("tests/counter.test.flux")],
        root: root.to_path_buf(),
    })
    .await
    .expect_err("Text has no onPress");
    assert!(err.to_string().contains("Text"), "{err}");
}

/// Running with no discoverable tests is an error, not a silent pass.
#[tokio::test]
async fn no_tests_discovered_is_an_error() {
    let tmp = TempDir::new().expect("temp dir");
    let root = tmp.path();
    let err = run(Command::Test {
        paths: vec![],
        root: root.to_path_buf(),
    })
    .await
    .expect_err("nothing to run");
    assert!(err.to_string().contains("no .test.flux"), "{err}");
}

/// Keep the unused-import lint quiet when the module gains helpers.
#[test]
fn fixtures_module_wired() {
    let tmp = TempDir::new().expect("temp dir");
    test_fixtures::write_counter(tmp.path(), 1);
    assert!(
        Path::new(tmp.path())
            .join("tests/counter.test.flux")
            .exists()
    );
}
