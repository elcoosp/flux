//! Shared `.flux test` fixtures for the CLI integration tests: the counter
//! component (identical to the harness fixture in
//! `flux-parity/tests/headless_app_test.rs`) plus its spec files.

use std::fs;
use std::path::Path;

/// The component under test (known-good dream syntax, same as the harness).
pub const COUNTER: &str = "\
compo Counter
    $count: Int = 0

    Column gap: 8.0
        Text text: \"tapped {count} times\"
        Button text: \"Increment\", onPress: || { count = count + 1 }
";

/// Writes the counter source + a one-tap spec expecting `count == expected`.
pub fn write_counter(root: &Path, expected: i64) {
    write_counter_source_only(root);
    let spec = serde_json::json!({
        "taps": [{ "node": "Button", "verb": "onPress", "times": 1 }],
        "expect": { "signals": { "count": expected } }
    });
    fs::write(
        root.join("tests/counter.test.json"),
        serde_json::to_string_pretty(&spec).expect("spec serializes"),
    )
    .expect("spec written");
}

/// Writes only `<root>/tests/counter.test.flux` (no companion spec).
pub fn write_counter_source_only(root: &Path) {
    let dir = root.join("tests");
    fs::create_dir_all(&dir).expect("tests dir");
    fs::write(dir.join("counter.test.flux"), COUNTER).expect("source written");
}
