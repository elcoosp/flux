//! The moved telemetry unit tests (FLUX-088 split of former `telemetry.rs`).
//!
//! Round-trip + conformance suites remain in `crates/flux-ir-serde/tests/`
//! (`telemetry_round_trip.rs`, `proptest_round_trip.rs`, …); these unit tests
//! pin the PerfRecord event's JSON document surviving each frame path.

use super::*;
use crate::frame::PROTOCOL_VERSION;

/// A representative `MetricRecord` JSON (PRD-J / FLUX-059). The DevTools
/// consumes this verbatim; the exact values are not asserted here — only
/// that the wire frame preserves the document byte-for-byte.
const SAMPLE_RECORD_JSON: &str = r#"{"scenario":"ios-imperative-dev","kind":"node-mutation","tree_size":50,"samples":[{"latency":1.2}]}"#;

#[test]
fn perf_record_round_trips_on_raw_frame() {
    let event = TelemetryEvent::perf_record(SAMPLE_RECORD_JSON);
    let frame = TelemetryFrame {
        version: PROTOCOL_VERSION,
        event_count: 1,
        events: vec![event],
    };
    let bytes = frame.to_bytes();
    let decoded = TelemetryFrame::from_bytes(&bytes).expect("frame decodes");
    assert_eq!(decoded.events.len(), 1);
    match &decoded.events[0] {
        TelemetryEvent::PerfRecord { json } => assert_eq!(json, SAMPLE_RECORD_JSON),
        other => panic!("expected PerfRecord, got {other:?}"),
    }
}

#[test]
fn perf_record_round_trips_on_enriched_frame() {
    let event = EnrichedTelemetryEvent::PerfRecord {
        json: SAMPLE_RECORD_JSON.to_string(),
    };
    let frame = EnrichedTelemetryFrame {
        version: PROTOCOL_VERSION,
        event_count: 1,
        events: vec![event],
    };
    let bytes = frame.to_bytes();
    let decoded = EnrichedTelemetryFrame::from_bytes(&bytes).expect("frame decodes");
    assert_eq!(decoded.events.len(), 1);
    match &decoded.events[0] {
        EnrichedTelemetryEvent::PerfRecord { json } => assert_eq!(json, SAMPLE_RECORD_JSON),
        other => panic!("expected PerfRecord, got {other:?}"),
    }
}

#[test]
fn perf_record_survives_enrich_pipeline() {
    // The dev server enriches a raw event client-side with no span; the
    // verbatim JSON must be preserved through that path too.
    let raw = TelemetryEvent::perf_record(SAMPLE_RECORD_JSON);
    let enriched = enrich_telemetry(raw);
    match enriched {
        EnrichedTelemetryEvent::PerfRecord { json } => assert_eq!(json, SAMPLE_RECORD_JSON),
        other => panic!("expected PerfRecord after enrich, got {other:?}"),
    }
}
