//! ADR-0048 Phase-2 decision gate (FLUX-065 / roadmap-to-1.0 §0.1).
//!
//! Plan row: `docs/roadmaps/flux-roadmap-to-1.0.md` §2 "0.1 Close the iOS
//! convergence question (blocking)" — *"Make the call, write the ADR
//! conclusion, and either port `FluxUIKit` … or formally ratify the imperative
//! `UIKit` tier as permanent."* `ADR-0048` §Decision, Phase 2 (gate) words the
//! acceptance criterion this test file pins:
//!
//! > **Phase 2 (gate).** Proceed with the full port **only if** the spike
//! > holds the < 3 ms budget and does not regress the single-update path by
//! > more than 10%. If it regresses materially, this ADR is **rejected** …
//! > Record the numbers either way; do not leave this as a half-done TODO.
//!
//! Until now that gate existed only as prose: `ci_ondevice` gated each leg's
//! absolute §3.10 budget independently, and nothing computed the relative
//! spike-vs-baseline comparison — so the port-or-ratify call could never fire
//! from a record run. These tests pin the decision as executable code over the
//! same `MetricRecord` schema the host legs emit (the record shapes are
//! byte-pinned by `on_device_record_contract.rs`).

use flux_perf_harness::adr48::{
    Adr48Decision, Adr48Error, Adr48ReportError, REGRESSION_TOLERANCE, adr48_decision, adr48_report,
};
use flux_perf_harness::metric::{
    LatencyMs, MetricKind, MetricKind as Kind, MetricRecord, MetricSample, Scenario,
};

/// Builds a node-mutation record for `scenario` whose **p95 is exactly
/// `p95_ms`** (nearest-rank over 20 samples: 18 quiet samples, the target as
/// the 19th, one outlier as the 20th).
fn leg_record(scenario: Scenario, tree_size: u64, p95_ms: f64) -> MetricRecord {
    let mut samples: Vec<MetricSample> = (0..18)
        .map(|_| MetricSample::latency(LatencyMs::from_raw(0.5)))
        .collect();
    samples.push(MetricSample::latency(LatencyMs::from_raw(p95_ms)));
    samples.push(MetricSample::latency(LatencyMs::from_raw(p95_ms * 4.0)));
    MetricRecord::new(scenario, MetricKind::NodeMutation, tree_size, samples)
}

/// The ADR-0048 Phase-2 acceptance criterion, positive arm: the spike holds
/// the < 3 ms budget *and* does not regress the single-update path by more
/// than 10% → proceed with the port, with the numbers carried on the verdict.
#[test]
fn spike_within_budget_and_ratio_proceeds_with_port() {
    let imperative = leg_record(Scenario::IosImperativeDev, 25, 1.0);
    let declarative = leg_record(Scenario::IosDeclarativeDev, 25, 1.05);

    let verdict = adr48_decision(&imperative, &declarative).expect("both legs are well-formed");

    assert_eq!(verdict.decision, Adr48Decision::ProceedWithPort);
    assert!((verdict.imperative_p95_ms - 1.0).abs() < 1e-9);
    assert!((verdict.declarative_p95_ms - 1.05).abs() < 1e-9);
    assert!((verdict.regression_ratio - 1.05).abs() < 1e-9);
    assert!(
        verdict.spike_budget.passed,
        "1.05ms is inside the 3ms budget"
    );
}

/// Regression arm: a spike slower than the baseline by more than the tolerance
/// regresses materially → the ADR is rejected and the imperative tier is
/// ratified (ADR-0048: "If it regresses materially, this ADR is rejected").
#[test]
fn regression_beyond_tolerance_ratifies_imperative() {
    let imperative = leg_record(Scenario::IosImperativeDev, 25, 1.0);
    let declarative = leg_record(Scenario::IosDeclarativeDev, 25, 1.11);

    let verdict = adr48_decision(&imperative, &declarative).expect("both legs are well-formed");

    assert_eq!(verdict.decision, Adr48Decision::RatifyImperative);
    assert!(
        verdict.reason.contains("regress"),
        "reason must say why: {}",
        verdict.reason
    );
}

/// Budget arm: even a flat ratio cannot proceed when the spike busts the
/// §3.10 < 3 ms budget — the budget is the first conjunct of the gate.
#[test]
fn budget_bust_ratifies_imperative_even_within_ratio() {
    let imperative = leg_record(Scenario::IosImperativeDev, 25, 3.0);
    let declarative = leg_record(Scenario::IosDeclarativeDev, 25, 3.1);

    let verdict = adr48_decision(&imperative, &declarative).expect("both legs are well-formed");

    assert_eq!(verdict.decision, Adr48Decision::RatifyImperative);
    assert!(!verdict.spike_budget.passed);
    assert!(
        verdict.reason.contains("budget"),
        "reason must name the budget bust: {}",
        verdict.reason
    );
}

/// The tolerance is inclusive: "no more than 10%" — exactly 1.10 still
/// proceeds; anything above does not.
#[test]
fn ratio_exactly_at_tolerance_is_not_a_regression() {
    assert!((REGRESSION_TOLERANCE - 1.10).abs() < 1e-9);

    let imperative = leg_record(Scenario::IosImperativeDev, 25, 1.0);
    let declarative = leg_record(Scenario::IosDeclarativeDev, 25, 1.10);
    let verdict = adr48_decision(&imperative, &declarative).expect("both legs are well-formed");
    assert_eq!(verdict.decision, Adr48Decision::ProceedWithPort);
}

/// The comparison is only meaningful for the same fixture: a declarative
/// record taken against a different tree size is rejected, not silently
/// compared (the ADR gate says "on the same device", i.e. the same harness
/// fixture).
#[test]
fn tree_size_mismatch_is_rejected() {
    let imperative = leg_record(Scenario::IosImperativeDev, 25, 1.0);
    let declarative = leg_record(Scenario::IosDeclarativeDev, 250, 1.05);

    let err = adr48_decision(&imperative, &declarative)
        .expect_err("comparing different fixtures is meaningless");
    assert_eq!(
        err,
        Adr48Error::TreeSizeMismatch {
            imperative: 25,
            declarative: 250
        }
    );
}

/// Each leg must be the record the ADR names: the imperative leg is
/// `ios-imperative-dev`, the spike leg is `ios-declarative-dev`, both
/// node-mutation (the "< 3 ms single-update" budget).
#[test]
fn wrong_scenario_or_kind_is_rejected() {
    let imperative = leg_record(Scenario::IosImperativeDev, 25, 1.0);

    let err = adr48_decision(&imperative, &imperative)
        .expect_err("the spike leg must be the ios-declarative-dev record");
    assert_eq!(
        err,
        Adr48Error::WrongScenario {
            leg: "declarative",
            expected: "ios-declarative-dev",
            actual: Scenario::IosImperativeDev
        }
    );

    let vm_dispatch = MetricRecord::new(
        Scenario::IosDeclarativeDev,
        Kind::VmDispatch,
        25,
        vec![MetricSample::latency(LatencyMs::from_raw(1.0))],
    );
    let err = adr48_decision(&imperative, &vm_dispatch)
        .expect_err("the spike budget is the node-mutation budget");
    assert_eq!(
        err,
        Adr48Error::WrongKind {
            leg: "declarative",
            actual: MetricKind::VmDispatch
        }
    );
}

/// A zero/negative baseline would make the regression ratio undefined or
/// negative; such a baseline is a broken measurement, not a free pass.
#[test]
fn non_positive_baseline_is_rejected() {
    let zero = MetricRecord::new(
        Scenario::IosImperativeDev,
        MetricKind::NodeMutation,
        25,
        vec![MetricSample::latency(LatencyMs::from_raw(0.0)); 20],
    );
    let declarative = leg_record(Scenario::IosDeclarativeDev, 25, 1.0);

    let err = adr48_decision(&zero, &declarative)
        .expect_err("a zero-latency baseline is a broken measurement");
    assert_eq!(err, Adr48Error::NonPositiveBaseline(0.0));
}

/// `adr48_report` locates the two legs among the full CI record file (the
/// Android record and the FLUX-056 scroll records share it) and runs the
/// decision over exactly those two.
#[test]
fn report_finds_the_two_legs_among_other_records() {
    let records = vec![
        leg_record(Scenario::AndroidDeclarativeDev, 50, 0.018),
        leg_record(Scenario::IosImperativeDev, 25, 1.0),
        leg_record(Scenario::IosDeclarativeDev, 25, 1.05),
        leg_record(Scenario::LoopbackE2e, 200, 43.0),
    ];

    let verdict = adr48_report(&records).expect("both legs present exactly once");
    assert_eq!(verdict.decision, Adr48Decision::ProceedWithPort);
}

/// Fail-closed: when a leg is missing, the report names every missing leg —
/// a partial collection must never silently pass as "decision recorded".
#[test]
fn report_names_missing_legs() {
    let records = vec![leg_record(Scenario::IosImperativeDev, 25, 1.0)];

    let err = adr48_report(&records).expect_err("the spike leg is missing");
    assert_eq!(
        err,
        Adr48ReportError::MissingLegs(vec!["ios-declarative-dev"])
    );

    let err = adr48_report(&[]).expect_err("no legs at all");
    assert_eq!(
        err,
        Adr48ReportError::MissingLegs(vec!["ios-imperative-dev", "ios-declarative-dev"])
    );
}

/// A duplicated leg is an ambiguous collection (e.g. two physical-device runs
/// concatenated) — rejected rather than compared against an arbitrary pick.
#[test]
fn report_rejects_duplicate_legs() {
    let records = vec![
        leg_record(Scenario::IosImperativeDev, 25, 1.0),
        leg_record(Scenario::IosImperativeDev, 25, 1.2),
        leg_record(Scenario::IosDeclarativeDev, 25, 1.05),
    ];

    let err = adr48_report(&records).expect_err("two baselines are ambiguous");
    assert_eq!(err, Adr48ReportError::DuplicateLeg("ios-imperative-dev"));
}

/// The recorded artifact: the verdict renders one stable machine-parsable line
/// that carries the decision AND the numbers ("Record the numbers either
/// way") — this is the line CI logs and the ADR conclusion cites.
#[test]
fn verdict_display_is_a_stable_machine_parsable_record() {
    let imperative = leg_record(Scenario::IosImperativeDev, 25, 1.0);
    let declarative = leg_record(Scenario::IosDeclarativeDev, 25, 1.05);
    let verdict = adr48_decision(&imperative, &declarative).expect("both legs are well-formed");

    let line = verdict.to_string();
    assert!(
        line.starts_with("ADR48_DECISION proceed-with-port"),
        "the recordable line: {line}"
    );
    assert!(
        line.contains("imperative_p95_ms=1.000"),
        "the recordable line: {line}"
    );
    assert!(
        line.contains("declarative_p95_ms=1.050"),
        "the recordable line: {line}"
    );
    assert!(line.contains("ratio=1.050"), "the recordable line: {line}");
    assert!(
        line.contains("spike_budget=PASS"),
        "the recordable line: {line}"
    );

    let rejected = adr48_decision(
        &leg_record(Scenario::IosImperativeDev, 25, 1.0),
        &leg_record(Scenario::IosDeclarativeDev, 25, 1.11),
    )
    .expect("both legs are well-formed");
    let line = rejected.to_string();
    assert!(
        line.starts_with("ADR48_DECISION ratify-imperative"),
        "the reject arm records its numbers too: {line}"
    );
}
