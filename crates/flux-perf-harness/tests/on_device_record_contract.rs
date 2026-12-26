//! Host-record wire contract for the render-perf harness (FLUX-066 / FLUX-065).
//!
//! Plan rows: `docs/issues/FLUX-066-on-device-render-perf-harness.md` — the host
//! tests emit "a `MetricRecord`-shaped JSON document (the same schema
//! `flux-perf-harness` consumes)" — and
//! `docs/issues/FLUX-065-ios-render-tier-convergence-decision.md`, whose
//! ADR-0048 Phase 0/1 measurement ("measure both tiers") only means something
//! if the *declarative* tier's record parses through the same schema.
//!
//! The schema is [`MetricRecord::from_json`] with kebab-case `scenario` /
//! `kind` tags and a `latency` sample key — exactly what the Android host
//! already emits (`runtimes/android/host/.../RenderPerfHarnessTest.kt`,
//! `"scenario":"android-declarative-dev","kind":"node-mutation","latency":…`).
//!
//! The iOS host tests (`runtimes/ios/Tests/`) are the other producers of these
//! documents, and only a macOS runner can execute them. This test therefore
//! pins the iOS emitters at the *source* level (the same cross-language pin
//! the repo's grep gates use): the JSON template each Swift test builds must
//! carry the canonical kebab-case tags and the `latency` sample key, so the
//! record the Swift test prints on a device parses here in CI. It also pins
//! the schema side with full JSON literals, byte-shaped like the emitters.

use flux_perf_harness::gate::{Budgets, evaluate};
use flux_perf_harness::metric::{MetricKind, MetricRecord, Scenario};

/// Path to the iOS host test sources, resolved from this crate's manifest dir
/// (the crate sits at `<root>/crates/flux-perf-harness`, the iOS tests at
/// `<root>/runtimes/ios/Tests`).
fn ios_test_source(name: &str) -> String {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../runtimes/ios/Tests/");
    std::fs::read_to_string(format!("{path}{name}")).unwrap_or_else(|e| {
        panic!("iOS host test source must be readable from the workspace: {name}: {e}")
    })
}

/// The JSON the iOS imperative-tier host test emits (byte-copy of the
/// `RenderPerfHarnessTests.testNodeMutationReconcileIsTimed` record template
/// after the schema fix).
const IOS_IMPERATIVE_RECORD: &str = r#"{"scenario":"ios-imperative-dev","kind":"node-mutation","tree_size":25,"samples":[{"latency":0.8,"size":1},{"latency":0.9,"size":1}]}"#;

/// The JSON the declarative-tier host test emits (byte-copy of the
/// `DeclarativeRenderPerfHarnessTests` record template): the ADR-0048
/// comparison leg, keyed to the schema's `ios-declarative-dev` scenario.
const IOS_DECLARATIVE_RECORD: &str = r#"{"scenario":"ios-declarative-dev","kind":"node-mutation","tree_size":25,"samples":[{"latency":0.8,"size":1},{"latency":0.9,"size":1}]}"#;

/// The JSON the Android host test emits (byte-copy of the
/// `RenderPerfHarnessTest` record template) — the reference shape.
const ANDROID_RECORD: &str = r#"{"scenario":"android-declarative-dev","kind":"node-mutation","tree_size":24,"samples":[{"latency":0.1},{"latency":0.2}]}"#;

/// Asserts the Swift source builds its `RENDER_PERF` JSON with the canonical
/// schema tags: kebab-case `scenario`/`kind` and the `latency` sample key.
fn assert_canonical_emitter(source: &str, file: &str, scenario: &str) {
    let template = format!("\"scenario\":\"{scenario}\",\"kind\":\"node-mutation\"");
    assert!(
        source.contains(&template),
        "{file} must emit scenario=\"{scenario}\" and kind=\"node-mutation\" \
         (kebab-case, the schema `MetricRecord::from_json` deserializes); \
         PascalCase or renamed tags make the record unparseable by the CI gate"
    );
    assert!(
        source.contains("\\\"latency\\\":"),
        "{file} must serialize samples with the `latency` key (the \
         `MetricSample.latency` field), not `latency_ms`"
    );
    assert!(
        !source.contains("latency_ms"),
        "{file} must not use the drifted `latency_ms` sample key"
    );
    assert!(
        !source.contains("\"IosImperativeDev\"") && !source.contains("\"NodeMutation\""),
        "{file} must not emit PascalCase scenario/kind tags — the serde schema \
         is kebab-case and rejects them, so a physical-device record would fail \
         the ci_ondevice gate as a parse error instead of being evaluated"
    );
}

#[test]
fn ios_imperative_emitter_matches_the_shared_schema() {
    let source = ios_test_source("RenderPerfHarnessTests.swift");
    assert_canonical_emitter(
        &source,
        "RenderPerfHarnessTests.swift",
        "ios-imperative-dev",
    );
}

#[test]
fn ios_declarative_emitter_matches_the_shared_schema() {
    // FLUX-065: the declarative SwiftUI tier must be measurable through the
    // same schema, or the ADR-0048 comparison has no shared gate.
    let source = ios_test_source("DeclarativeRenderPerfHarnessTests.swift");
    assert_canonical_emitter(
        &source,
        "DeclarativeRenderPerfHarnessTests.swift",
        "ios-declarative-dev",
    );
}

#[test]
fn ios_imperative_record_parses_through_the_shared_schema() {
    let rec = MetricRecord::from_json(IOS_IMPERATIVE_RECORD)
        .expect("iOS host record must parse through MetricRecord::from_json");
    assert_eq!(rec.scenario, Scenario::IosImperativeDev);
    assert_eq!(rec.kind, MetricKind::NodeMutation);
    assert_eq!(rec.tree_size, 25);
    assert_eq!(rec.samples.len(), 2);
    // The sample key is `latency`, not `latency_ms` — a drifted key is a
    // deserialization error, so the drifted record never reached the gate.
    let first = rec.samples[0].latency.as_f64();
    assert!((first - 0.8).abs() < 1e-9, "latency value must round-trip");
}

#[test]
fn ios_declarative_record_parses_through_the_shared_schema() {
    let rec = MetricRecord::from_json(IOS_DECLARATIVE_RECORD)
        .expect("declarative-tier host record must parse through MetricRecord::from_json");
    assert_eq!(rec.scenario, Scenario::IosDeclarativeDev);
    assert_eq!(rec.kind, MetricKind::NodeMutation);
}

#[test]
fn android_record_parses_through_the_shared_schema() {
    let rec = MetricRecord::from_json(ANDROID_RECORD)
        .expect("Android host record must parse through MetricRecord::from_json");
    assert_eq!(rec.scenario, Scenario::AndroidDeclarativeDev);
    assert_eq!(rec.kind, MetricKind::NodeMutation);
}

#[test]
fn both_ios_tiers_are_gated_by_the_budget_the_gate_enforces() {
    // §3.10 "< 3 ms" node-mutation budget applies to every scenario that
    // measures it — including the new declarative tier — so a regression in
    // either tier fails the same CI gate (FLUX-066 Testing Decisions).
    let budgets = Budgets::v1();
    let over_budget = MetricRecord::from_json(
        r#"{"scenario":"ios-declarative-dev","kind":"node-mutation","tree_size":25,"samples":[{"latency":3.5}]}"#,
    )
    .expect("parse");
    let verdict = evaluate(&over_budget, &budgets);
    assert!(
        !verdict.passed,
        "declarative tier must be gated at the §3.10 ceiling"
    );
    assert!((verdict.ceiling - 3.0).abs() < 1e-9);

    let under_budget = MetricRecord::from_json(IOS_DECLARATIVE_RECORD).expect("parse");
    assert!(evaluate(&under_budget, &budgets).passed);
}

/// Path to the Android host test sources (same repo-relative resolution as
/// [`ios_test_source`]).
fn android_test_source(name: &str) -> String {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../runtimes/android/host/src/test/kotlin/dev/flux/host/"
    );
    std::fs::read_to_string(format!("{path}{name}")).unwrap_or_else(|e| {
        panic!("Android host test source must be readable from the workspace: {name}: {e}")
    })
}

/// The dirty-set record the Android size instrumentation emits (roadmap §0.2:
/// "dirty-subset reconciliation size vs full-tree size"): one `size` sample per
/// frame, the sample carried beside the (unused) `latency` key.
const ANDROID_DIRTY_SIZE_RECORD: &str = r#"{"scenario":"android-declarative-dev","kind":"dirty-reconcile-size","tree_size":51,"samples":[{"latency":0.0,"size":1},{"latency":0.0,"size":2}]}"#;

/// The full-tree counterpart record: one `size` sample, the whole tree.
const ANDROID_FULL_SIZE_RECORD: &str = r#"{"scenario":"android-declarative-dev","kind":"full-reconcile-size","tree_size":51,"samples":[{"latency":0.0,"size":51}]}"#;

#[test]
fn android_size_emitters_match_the_shared_schema() {
    // Roadmap §0.2 instruments "dirty-subset reconciliation size vs full-tree
    // size" on a real host: the Android harness must emit both records through
    // the same kebab-case schema so ci_ondevice gates them like every other
    // host record.
    let source = android_test_source("RenderPerfHarnessTest.kt");
    // The Kotlin emitter is a normal string literal, so its quotes are
    // backslash-escaped in the source text — the template matches those bytes.
    for (kind, template) in [
        (
            "dirty-reconcile-size",
            "\\\"scenario\\\":\\\"android-declarative-dev\\\",\\\"kind\\\":\\\"dirty-reconcile-size\\\"",
        ),
        (
            "full-reconcile-size",
            "\\\"scenario\\\":\\\"android-declarative-dev\\\",\\\"kind\\\":\\\"full-reconcile-size\\\"",
        ),
    ] {
        assert!(
            source.contains(template),
            "RenderPerfHarnessTest.kt must emit a `{kind}` record with the \
             canonical kebab-case tags so the size instrumentation parses in \
             the ci_ondevice gate"
        );
    }
    assert!(
        source.contains("\\\"size\\\":"),
        "RenderPerfHarnessTest.kt must serialize size samples with the `size` \
         key (MetricSample.size), not a renamed field"
    );
}

#[test]
fn android_size_records_parse_through_the_shared_schema() {
    let dirty = MetricRecord::from_json(ANDROID_DIRTY_SIZE_RECORD)
        .expect("dirty-set record must parse through MetricRecord::from_json");
    assert_eq!(dirty.scenario, Scenario::AndroidDeclarativeDev);
    assert_eq!(dirty.kind, MetricKind::DirtyReconcileSize);
    assert_eq!(dirty.samples[0].size, Some(1));

    let full = MetricRecord::from_json(ANDROID_FULL_SIZE_RECORD)
        .expect("full-tree record must parse through MetricRecord::from_json");
    assert_eq!(full.kind, MetricKind::FullReconcileSize);
    assert_eq!(full.samples[0].size, Some(51));
}

#[test]
fn android_size_records_pass_the_size_gate_and_carry_the_ratio() {
    // Size kinds are not latency-gated (Budgets::v1: "size, not latency") but
    // they must still flow through the same gate so the records are verified,
    // not asserted — and the dirty/full ratio must be computable from them.
    let budgets = Budgets::v1();
    let dirty = MetricRecord::from_json(ANDROID_DIRTY_SIZE_RECORD).expect("parse");
    assert!(
        evaluate(&dirty, &budgets).passed,
        "size kinds are not latency-gated"
    );

    let full = MetricRecord::from_json(ANDROID_FULL_SIZE_RECORD).expect("parse");
    let dirty_median = dirty
        .size_p50()
        .expect("dirty-set record carries size samples");
    let full_size = full
        .size_p50()
        .expect("full-tree record carries size samples");
    assert!(
        dirty_median < full_size,
        "the dirty subset ({dirty_median}) must be smaller than the full tree \
         ({full_size}) for single-leaf writes — the R1 invariant the roadmap's \
         dirty-vs-full instrumentation exists to verify"
    );
}
