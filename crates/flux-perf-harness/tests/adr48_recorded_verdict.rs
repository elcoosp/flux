//! The recorded ADR-0048 verdict artifact (FLUX-065 / roadmap-to-1.0 §0.1).
//!
//! Plan row: `docs/issues/FLUX-065-ios-render-tier-convergence-decision.md`
//! (Phase 0 — the earliest row with an undone noun) through
//! `docs/roadmaps/flux-roadmap-to-1.0.md` §2 "0.1 Close the iOS convergence
//! question (blocking)". ADR-0048 §Decision, Phase 2 (gate), words the
//! acceptance criterion this file pins:
//!
//! > **Phase 2 (gate).** Proceed with the full port **only if** the spike
//! > holds the < 3 ms budget and does not regress the single-update path by
//! > more than 10%. If it regresses materially, this ADR is **rejected** …
//! > Record the numbers either way; do not leave this as a half-done TODO.
//!
//! "Record the numbers either way" was previously unfulfillable as stated:
//! `adr48_decision` printed the verdict to the CI log and nothing persisted
//! it, so the decision existed only as ephemeral stdout and could neither be
//! carried into the ADR/AGENTS.md closure nor be re-checked later. These
//! tests pin the recorded artifact: a [`RecordedVerdict`] embeds the two
//! measured legs and the decision they produce, round-trips through JSON,
//! and *verifies* — re-evaluating the gate over its own embedded legs and
//! failing closed when any recorded number or decision drifts from the
//! evidence (the repo's RED-ON-REVERT doctrine, applied to the decision
//! itself).

use flux_perf_harness::adr48::recorded::{RecordedVerdict, RecordedVerdictError};
use flux_perf_harness::adr48::{Adr48Decision, REGRESSION_TOLERANCE};
use flux_perf_harness::metric::{LatencyMs, MetricKind, MetricRecord, MetricSample, Scenario};

/// Builds a node-mutation record for `scenario` whose **p95 is exactly
/// `p95_ms`** (nearest-rank over 20 samples: 18 quiet samples, the target as
/// the 19th, one outlier as the 20th — same construction as
/// `adr48_decision_gate.rs`).
fn leg_record(scenario: Scenario, tree_size: u64, p95_ms: f64) -> MetricRecord {
    let mut samples: Vec<MetricSample> = (0..18)
        .map(|_| MetricSample::latency(LatencyMs::from_raw(0.5)))
        .collect();
    samples.push(MetricSample::latency(LatencyMs::from_raw(p95_ms)));
    samples.push(MetricSample::latency(LatencyMs::from_raw(p95_ms * 4.0)));
    MetricRecord::new(scenario, MetricKind::NodeMutation, tree_size, samples)
}

/// A well-formed two-leg collection whose spike holds the budget and the
/// regression tolerance → the recorded decision must be `ProceedWithPort`.
fn proceeding_collection() -> Vec<MetricRecord> {
    vec![
        leg_record(Scenario::IosImperativeDev, 25, 1.0),
        leg_record(Scenario::IosDeclarativeDev, 25, 1.05),
    ]
}

/// The recorded artifact carries the decision, both p95s, the ratio, the
/// spike-budget verdict, and both embedded legs — and `verify` re-derives
/// all of them from the legs without drift.
#[test]
fn recorded_verdict_round_trips_and_verifies() {
    let records = proceeding_collection();
    let recorded = RecordedVerdict::evaluate(&records).expect("both legs are well-formed");

    assert_eq!(recorded.decision, Adr48Decision::ProceedWithPort);
    assert!((recorded.imperative_p95_ms - 1.0).abs() < 1e-9);
    assert!((recorded.declarative_p95_ms - 1.05).abs() < 1e-9);
    assert!((recorded.regression_ratio - 1.05).abs() < 1e-9);
    assert!(
        recorded.spike_budget_passed,
        "1.05ms is inside the 3ms budget"
    );
    assert_eq!(recorded.imperative_leg.scenario, Scenario::IosImperativeDev);
    assert_eq!(
        recorded.declarative_leg.scenario,
        Scenario::IosDeclarativeDev
    );

    let json = recorded.to_json().expect("serialize");
    let parsed = RecordedVerdict::from_json(&json).expect("deserialize");

    // The JSON round-trip preserves the decision and every recorded number.
    assert_eq!(parsed.decision, recorded.decision);
    assert_eq!(parsed.imperative_p95_ms, recorded.imperative_p95_ms);
    assert_eq!(parsed.declarative_p95_ms, recorded.declarative_p95_ms);
    assert_eq!(parsed.regression_ratio, recorded.regression_ratio);
    assert_eq!(parsed.spike_budget_passed, recorded.spike_budget_passed);
    assert_eq!(parsed.spike_ceiling_ms, recorded.spike_ceiling_ms);
    assert!(parsed.verify().is_ok(), "a faithful artifact verifies");

    // The kebab-case decision tag in the JSON matches ADR-0048's wording and
    // the Adr48Verdict Display line ("proceed-with-port").
    assert!(json.contains("\"decision\":\"proceed-with-port\""));
}

/// The regression arm: a spike slower than the baseline by more than the
/// tolerance records `RatifyImperative` — both outcomes are valid closures of
/// the ADR-0048 question, and both must record + verify.
#[test]
fn regressed_spike_records_ratify_imperative_and_verifies() {
    let records = vec![
        leg_record(Scenario::IosImperativeDev, 25, 1.0),
        leg_record(Scenario::IosDeclarativeDev, 25, 2.0),
    ];
    let recorded = RecordedVerdict::evaluate(&records).expect("well-formed legs");
    assert_eq!(recorded.decision, Adr48Decision::RatifyImperative);
    assert!(recorded.regression_ratio > REGRESSION_TOLERANCE);
    let parsed =
        RecordedVerdict::from_json(&recorded.to_json().expect("serialize")).expect("deserialize");
    assert!(parsed.verify().is_ok());
}

/// A recorded decision that no longer follows from its embedded legs must
/// fail closed: the artifact is the evidence chain, and editing the decision
/// field without re-measuring breaks it.
#[test]
fn tampered_decision_fails_verification() {
    let recorded = RecordedVerdict::evaluate(&proceeding_collection()).expect("well-formed legs");
    let mut json = recorded.to_json().expect("serialize");
    json = json.replace(
        "\"decision\":\"proceed-with-port\"",
        "\"decision\":\"ratify-imperative\"",
    );
    let parsed = RecordedVerdict::from_json(&json).expect("schema still parses");
    match parsed.verify() {
        Err(RecordedVerdictError::DecisionDrift {
            recorded,
            recomputed,
        }) => {
            assert_eq!(recorded, "ratify-imperative");
            assert_eq!(recomputed, "proceed-with-port");
        }
        other => panic!("expected DecisionDrift, got {other:?}"),
    }
}

/// A recorded number that disagrees with the embedded legs must fail closed:
/// the artifact cannot claim an imperative baseline of 0.5ms when its own
/// embedded leg measures 1.0ms.
#[test]
fn tampered_number_fails_verification() {
    let recorded = RecordedVerdict::evaluate(&proceeding_collection()).expect("well-formed legs");
    let mut value: serde_json::Value =
        serde_json::from_str(&recorded.to_json().expect("serialize")).expect("artifact JSON");
    value["imperative_p95_ms"] = serde_json::json!(0.5);
    let json = serde_json::to_string(&value).expect("re-serialize");
    let parsed = RecordedVerdict::from_json(&json).expect("schema still parses");
    match parsed.verify() {
        Err(RecordedVerdictError::NumberDrift { field, .. }) => {
            assert_eq!(field, "imperative_p95_ms");
        }
        other => panic!("expected NumberDrift, got {other:?}"),
    }
}

/// Legs measured against different fixture trees cannot produce a faithful
/// artifact at all: `adr48_decision` refuses them (`TreeSizeMismatch`), so
/// `evaluate` must propagate that refusal instead of recording anything.
#[test]
fn mismatched_tree_sizes_refuse_to_record() {
    let records = vec![
        leg_record(Scenario::IosImperativeDev, 25, 1.0),
        leg_record(Scenario::IosDeclarativeDev, 50, 1.05),
    ];
    match RecordedVerdict::evaluate(&records) {
        Err(_) => {}
        Ok(recorded) => panic!("mismatched fixtures must not record: {recorded:?}"),
    }
}

/// A partial collection (one leg, not the other) fails closed — the
/// `adr48_report`'s [`MissingLegs`](flux_perf_harness::adr48::Adr48ReportError::MissingLegs) contract carries through `evaluate`.
#[test]
fn partial_collection_fails_closed() {
    let records = vec![leg_record(Scenario::IosImperativeDev, 25, 1.0)];
    assert!(matches!(
        RecordedVerdict::evaluate(&records),
        Err(RecordedVerdictError::Report(_))
    ));
}

/// The artifact schema is versioned: an unknown `schema_version` must be
/// rejected at deserialize time, not silently re-interpreted.
#[test]
fn unknown_schema_version_is_rejected() {
    let recorded = RecordedVerdict::evaluate(&proceeding_collection()).expect("well-formed legs");
    let json = recorded.to_json().expect("serialize");
    let bumped = json.replace("\"schema_version\":1", "\"schema_version\":99");
    assert!(
        RecordedVerdict::from_json(&bumped).is_err(),
        "schema_version 99 must not deserialize"
    );
}

/// Unknown fields are rejected (fail-closed schema, matching the repo's
/// "tolerant decode is decode-side only" posture): a future field must bump
/// the schema version, not ride along silently.
#[test]
fn unknown_fields_are_rejected() {
    let recorded = RecordedVerdict::evaluate(&proceeding_collection()).expect("well-formed legs");
    let json = recorded.to_json().expect("serialize");
    let extended = json.replace(
        "{\"schema_version\":1",
        "{\"schema_version\":1,\"future_field\":true",
    );
    assert!(
        RecordedVerdict::from_json(&extended).is_err(),
        "unknown fields must not deserialize"
    );
}

/// The recorded artifact embeds the raw legs, so the evidence is auditable
/// without the original records file: the emitted JSON carries both legs'
/// scenario tags and sample payloads.
#[test]
fn artifact_embeds_both_legs_for_audit() {
    let records = proceeding_collection();
    let recorded = RecordedVerdict::evaluate(&records).expect("well-formed legs");
    let json = recorded.to_json().expect("serialize");
    assert!(json.contains("\"imperative_leg\""));
    assert!(json.contains("\"declarative_leg\""));
    assert!(json.contains("\"ios-imperative-dev\""));
    assert!(json.contains("\"ios-declarative-dev\""));
    // The embedded legs round-trip byte-comparable through the artifact.
    let parsed = RecordedVerdict::from_json(&json).expect("deserialize");
    assert_eq!(parsed.imperative_leg, records[0]);
    assert_eq!(parsed.declarative_leg, records[1]);
}
