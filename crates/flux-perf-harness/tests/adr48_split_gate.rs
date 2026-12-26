//! FLUX-088 slice gate: `crates/flux-perf-harness/src/adr48.rs` is split into
//! single-responsibility modules (decision gate + collection report).
//!
//! Plan (docs/issues/FLUX-088-split-oversized-files.md, Solution): "split each
//! file into single-responsibility modules (no `mod.rs` — AGENTS.md §2.1)"
//! with AGENTS.md §1.2 "No files longer than 300 lines." as the cap the
//! FLUX-087 gate enforces. The allowlist header pins the flip side: "Do NOT
//! add new paths here to silence the gate — fix the file instead."
//!
//! This gate pins the slice's acceptance criterion end to end:
//! 1. the split file is back under the 300-line cap;
//! 2. it is not (and does not become) an active `ci-size-gate.allowlist`
//!    escape hatch — the fix is the split, not the allowlist;
//! 3. the decision-gate behavior is unchanged through the real seam —
//!    `adr48_decision` over measured leg pairs (proceed / ratify / malformed)
//!    and `adr48_report` over a collected record file (found / missing /
//!    duplicate legs), the exact contract `ci_ondevice --adr48-decision`
//!    drives in CI.

use std::path::PathBuf;

use flux_perf_harness::{
    Adr48Decision, Adr48Error, Adr48ReportError, Adr48Verdict, MetricKind, MetricRecord,
    MetricSample, Scenario, adr48_decision, adr48_report,
};
use flux_perf_harness::{LatencyMs, REGRESSION_TOLERANCE};

fn repo_root() -> PathBuf {
    let mut p = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    p.push("..");
    p.push("..");
    p
}

fn allowlist_path() -> PathBuf {
    repo_root().join("scripts").join("ci-size-gate.allowlist")
}

fn adr48_source_path() -> PathBuf {
    let mut p = repo_root();
    p.push("crates");
    p.push("flux-perf-harness");
    p.push("src");
    p.push("adr48.rs");
    p
}

/// FLUX-088 / AGENTS.md §1.2: after the split, `adr48.rs` is the decision-gate
/// module and must sit under the same 300-line cap the FLUX-087 gate enforces
/// on every other non-allowlisted file.
#[test]
fn adr48_module_is_under_the_300_line_cap() {
    let text = std::fs::read_to_string(adr48_source_path())
        .expect("src/adr48.rs must exist in the flux-perf-harness crate");
    let lines = text.lines().count();
    assert!(
        lines <= 300,
        "FLUX-088 gate: src/adr48.rs still has {lines} lines (cap 300) — \
         split it into adr48/ single-responsibility modules"
    );
}

/// FLUX-088: "Adding an entry requires justification in the PR." This file
/// was never allowlisted — it grew past the cap after the seed, so the fix
/// is the split. The gate fails if anyone ever silences it via the allowlist.
#[test]
fn adr48_is_not_allowlisted() {
    let text = std::fs::read_to_string(allowlist_path()).expect("allowlist must exist");
    let active = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .any(|line| line == "crates/flux-perf-harness/src/adr48.rs");
    assert!(
        !active,
        "FLUX-088 gate: crates/flux-perf-harness/src/adr48.rs is exempt in \
         scripts/ci-size-gate.allowlist — fix the file (split it) instead of \
         allowlisting it"
    );
}

/// A `node-mutation` leg with a constant p95-friendly sample set.
fn leg(scenario: Scenario, tree_size: u64, p95_ms: f64) -> MetricRecord {
    let mut samples = Vec::new();
    for _ in 0..20 {
        samples.push(MetricSample::latency(
            LatencyMs::try_from_raw(p95_ms).expect("finite"),
        ));
    }
    MetricRecord::new(scenario, MetricKind::NodeMutation, tree_size, samples)
}

/// The proceed branch: the spike holds the < 3 ms budget and stays inside the
/// 10% regression tolerance — the decision the ADR-0048 gate records.
#[test]
fn decision_proceeds_when_spike_holds_budget_and_tolerance() {
    let verdict = adr48_decision(
        &leg(Scenario::IosImperativeDev, 50, 1.0),
        &leg(Scenario::IosDeclarativeDev, 50, 1.05),
    )
    .expect("well-formed legs");
    let Adr48Verdict {
        decision,
        regression_ratio,
        spike_budget,
        ..
    } = verdict;
    assert_eq!(decision, Adr48Decision::ProceedWithPort);
    assert!((regression_ratio - 1.05).abs() < 1e-9);
    assert!(spike_budget.passed, "1.05 ms must hold the < 3 ms budget");
}

/// The ratify branch: the spike busts the §3.10 budget, so the imperative
/// tier is ratified regardless of the regression ratio.
#[test]
fn decision_ratifies_when_spike_busts_budget() {
    let verdict = adr48_decision(
        &leg(Scenario::IosImperativeDev, 50, 1.0),
        &leg(Scenario::IosDeclarativeDev, 50, 5.0),
    )
    .expect("well-formed legs");
    assert_eq!(verdict.decision, Adr48Decision::RatifyImperative);
    assert!(
        !verdict.spike_budget.passed,
        "5 ms must bust the < 3 ms budget"
    );
    assert!(
        verdict.reason.contains("budget"),
        "the recorded reason must name the budget failure: {}",
        verdict.reason
    );
}

/// The tolerance branch: the spike holds the budget but regresses the
/// imperative baseline beyond the 10% tolerance.
#[test]
fn decision_ratifies_when_regression_exceeds_tolerance() {
    let baseline = 1.0;
    let spike = baseline * REGRESSION_TOLERANCE + 0.5;
    let verdict = adr48_decision(
        &leg(Scenario::IosImperativeDev, 50, baseline),
        &leg(Scenario::IosDeclarativeDev, 50, spike),
    )
    .expect("well-formed legs");
    assert_eq!(verdict.decision, Adr48Decision::RatifyImperative);
    assert!(verdict.spike_budget.passed, "still under 3 ms");
    assert!(
        verdict.reason.contains("regresses"),
        "the recorded reason must name the regression: {}",
        verdict.reason
    );
}

/// Malformed legs fail closed with the typed error, never a free pass.
#[test]
fn decision_rejects_malformed_legs() {
    let mismatch = adr48_decision(
        &leg(Scenario::IosImperativeDev, 50, 1.0),
        &leg(Scenario::IosDeclarativeDev, 100, 1.0),
    )
    .expect_err("tree-size mismatch must error");
    assert!(
        matches!(mismatch, Adr48Error::TreeSizeMismatch { .. }),
        "got: {mismatch:?}"
    );

    let wrong_kind = adr48_decision(
        &MetricRecord::new(
            Scenario::IosImperativeDev,
            MetricKind::VmDispatch,
            50,
            vec![MetricSample::latency(
                LatencyMs::try_from_raw(1.0).expect("finite"),
            )],
        ),
        &leg(Scenario::IosDeclarativeDev, 50, 1.0),
    )
    .expect_err("wrong kind must error");
    assert!(
        matches!(wrong_kind, Adr48Error::WrongKind { .. }),
        "got: {wrong_kind:?}"
    );
}

/// The collection report locates the two legs in a mixed record file (the
/// Android record and FLUX-056 scroll records must not confuse it).
#[test]
fn report_finds_legs_in_a_mixed_collection() {
    let mixed = vec![
        leg(Scenario::AndroidDeclarativeDev, 50, 0.018),
        leg(Scenario::DevLoopCore, 1_000, 0.4),
        leg(Scenario::IosImperativeDev, 50, 1.0),
        leg(Scenario::IosDeclarativeDev, 50, 1.05),
    ];
    let verdict = adr48_report(&mixed).expect("both legs present exactly once");
    assert_eq!(verdict.decision, Adr48Decision::ProceedWithPort);
}

/// A partial collection fails closed: one leg without the other is a broken
/// run, not a recorded decision.
#[test]
fn report_fails_closed_on_missing_legs() {
    let one_leg = vec![leg(Scenario::IosImperativeDev, 50, 1.0)];
    let error = adr48_report(&one_leg).expect_err("missing declarative leg");
    let Adr48ReportError::MissingLegs(missing) = error else {
        panic!("expected MissingLegs, got: {error:?}")
    };
    assert_eq!(missing, vec!["ios-declarative-dev"]);
}

/// A duplicated leg fails closed: concatenated device runs must not silently
/// record numbers that match no single run.
#[test]
fn report_fails_closed_on_duplicate_legs() {
    let duplicated = vec![
        leg(Scenario::IosImperativeDev, 50, 1.0),
        leg(Scenario::IosImperativeDev, 50, 1.2),
        leg(Scenario::IosDeclarativeDev, 50, 1.05),
    ];
    let error = adr48_report(&duplicated).expect_err("duplicated imperative leg");
    assert!(
        matches!(error, Adr48ReportError::DuplicateLeg("ios-imperative-dev")),
        "got: {error:?}"
    );
}
