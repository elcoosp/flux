//! The `<stem>.test.json` companion spec: its serde types, the expectation
//! evaluation against the tapped component, and the JSON↔`Value` display
//! mapping used when comparing expected values against live signal cells.

use anyhow::{Context, anyhow, bail};
use flux_parity::ComponentUnderTest;
use flux_syntax::Value;
use serde::Deserialize;

/// One synthetic tap from the spec.
#[derive(Debug, Deserialize)]
pub(crate) struct TapSpec {
    /// The primitive/component name to tap (e.g. `"Button"`).
    pub(crate) node: String,
    /// The canonical event verb (e.g. `"onPress"`; `onClick` is aliased by the
    /// grammar, not here — spec verbs are canonical).
    pub(crate) verb: String,
    /// How many times to dispatch the handler (defaults to 1).
    #[serde(default)]
    pub(crate) times: u32,
}

/// Structural expectations over the dev shadow tree.
#[derive(Debug, Deserialize, Default)]
pub(crate) struct ViewExpect {
    /// Every name must appear at least once in the shadow tree.
    #[serde(default)]
    contains: Vec<String>,
    /// Exact per-name node counts.
    #[serde(default)]
    count: std::collections::BTreeMap<String, u32>,
}

/// The `expect` half of a test spec.
#[derive(Debug, Deserialize, Default)]
pub(crate) struct ExpectSpec {
    /// Signal-name → expected value, compared against the live cells after all
    /// taps.
    #[serde(default)]
    signals: std::collections::BTreeMap<String, serde_json::Value>,
    /// Structural shadow-tree expectations.
    #[serde(default)]
    view: ViewExpect,
}

/// A parsed `<stem>.test.json` companion spec.
#[derive(Debug, Deserialize, Default)]
pub(crate) struct TestSpec {
    /// Taps applied in order to the rendered component.
    #[serde(default)]
    pub(crate) taps: Vec<TapSpec>,
    /// Expectations evaluated after all taps.
    #[serde(default)]
    pub(crate) expect: ExpectSpec,
}

/// Evaluates the spec's expectations against the tapped component.
pub(crate) fn check_expectations(comp: &ComponentUnderTest, spec: &TestSpec) -> anyhow::Result<()> {
    let mut failures: Vec<String> = Vec::new();
    for (name, expected) in &spec.expect.signals {
        let expected_text = expect_value(expected)?;
        // An unwritten cell reads `None` — the same "no value" as `null`.
        let actual_text = comp
            .signal(name)
            .map_err(|e| anyhow!("{e}"))?
            .map(|v| display_value(v, comp))
            .unwrap_or_else(|| "null".to_owned());
        if actual_text != expected_text {
            failures.push(format!(
                "signal `{name}` expected {expected_text}, got {actual_text}"
            ));
        }
    }
    for name in &spec.expect.view.contains {
        if comp.count(name) == 0 {
            failures.push(format!("shadow tree does not contain `{name}`"));
        }
    }
    for (name, expected_count) in &spec.expect.view.count {
        let actual = comp.count(name);
        if actual != *expected_count as usize {
            failures.push(format!(
                "shadow tree has {actual} `{name}` node(s), expected {expected_count}"
            ));
        }
    }
    if failures.is_empty() {
        Ok(())
    } else {
        bail!("{}", failures.join("; "))
    }
}

/// Maps a JSON expectation to the display text it is compared against.
///
/// Integers/floats/bools render as their literal; strings compare by resolved
/// text (the runner resolves the cell's `StringId` through the real string
/// table); `null` matches a `Value::Null` cell.
fn expect_value(v: &serde_json::Value) -> anyhow::Result<String> {
    match v {
        serde_json::Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                Ok(i.to_string())
            } else {
                let f = n.as_f64().context("expected value must be a number")?;
                Ok(format!("{f:?}"))
            }
        }
        serde_json::Value::String(s) => Ok(format!("\"{s}\"")),
        serde_json::Value::Bool(b) => Ok(b.to_string()),
        serde_json::Value::Null => Ok("null".to_owned()),
        other => bail!("unsupported expected value {other}: use a number, string, bool, or null"),
    }
}

/// Renders a live cell value for comparison/reporting: strings resolve to
/// `"text"` through the real string table, other values render as literals.
fn display_value(value: Value, comp: &ComponentUnderTest) -> String {
    match value {
        Value::Str(id) => match comp.lowered.arena.string_table().resolve(id) {
            Some(text) => format!("\"{text}\""),
            None => format!("Str({id})"),
        },
        Value::Int(i) => i.to_string(),
        Value::Float(f) => format!("{f:?}"),
        Value::Bool(b) => b.to_string(),
        Value::Null => "null".to_owned(),
        other => format!("{other:?}"),
    }
}
