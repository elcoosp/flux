//! Unit tests for the DevTools state machine (moved verbatim from the
//! pre-split `state.rs` test module; FLUX-088 slice 15). The split itself is
//! pinned end-to-end by `crates/flux-devtools-ui/tests/state_split_gate.rs`.

use super::*;
use crate::time_travel::{LogEntry, LogLevel, NetworkPhase};
use flux_ir_serde::EnrichedTelemetryEvent;
use flux_syntax::Value;

fn step(offset: u32) -> EnrichedTelemetryEvent {
    EnrichedTelemetryEvent::VmStep {
        bytecode_offset: offset,
        opcode: 0x03,
        registers: Box::new(std::array::from_fn(|_| Value::Null)),
        gas_remaining: 10,
        source_span: None,
    }
}

#[test]
fn toggle_signal_selection_switches_and_deselects() {
    let state = DevToolsState::new();
    // Selecting a signal reveals it as the active selection.
    state.toggle_signal_selection(7);
    assert_eq!(state.selected_signal(), Some(7));
    // Selecting a different signal switches the selection.
    state.toggle_signal_selection(12);
    assert_eq!(state.selected_signal(), Some(12));
    // Selecting the same signal again deselects it.
    state.toggle_signal_selection(12);
    assert_eq!(state.selected_signal(), None);
}

#[test]
fn toggle_pane_flips_visibility_and_reports_new_state() {
    let state = DevToolsState::new();
    // Every pane starts visible.
    assert!(state.is_pane_visible(PaneTarget::Tree));
    // Hiding a pane reports it as not visible.
    assert!(!state.toggle_pane(PaneTarget::Tree));
    assert!(!state.is_pane_visible(PaneTarget::Tree));
    // Other panes are unaffected.
    assert!(state.is_pane_visible(PaneTarget::Logs));
    // Toggling again restores visibility.
    assert!(state.toggle_pane(PaneTarget::Tree));
    assert!(state.is_pane_visible(PaneTarget::Tree));
}

#[test]
fn handle_telemetry_updates_live_and_timeline() {
    let state = DevToolsState::new();
    state.handle_telemetry(step(4));
    state.handle_telemetry(step(8));
    assert_eq!(state.timeline_len(), 2);
    assert_eq!(state.vm_state().bytecode_offset, Some(8));
}

#[test]
fn state_at_replays_prefix() {
    let state = DevToolsState::new();
    state.handle_telemetry(step(4));
    state.handle_telemetry(step(8));
    // Index 0 must reconstruct to offset 4, not the live offset 8.
    let at_zero = state.state_at(0).expect("index 0 present");
    assert_eq!(at_zero.bytecode_offset, Some(4));
    let at_one = state.state_at(1).expect("index 1 present");
    assert_eq!(at_one.bytecode_offset, Some(8));
    assert!(state.state_at(2).is_none());
}

#[test]
fn ingest_log_appends_to_retained_buffer() {
    let state = DevToolsState::new();
    state.ingest_log(LogEntry::new(
        LogLevel::Info,
        "flux-devserver",
        "listening on :7331",
    ));
    state.ingest_log(LogEntry::new(LogLevel::Error, "flux-host", "boom"));
    let logs = state.log_snapshot();
    assert_eq!(logs.len(), 2);
    assert_eq!(logs[0].target, "flux-devserver");
    assert_eq!(logs[1].level, LogLevel::Error);
    assert_eq!(logs[1].render(), "E flux-host: boom");
}

#[test]
fn ingest_network_pairs_request_and_response() {
    // FLUX-060 network inspector: a request starts the exchange pending, a
    // response completes it, and a response with no retained request is
    // dropped (no fabricated row).
    let state = DevToolsState::new();
    state.ingest_network_request(
        1,
        "GET".into(),
        "https://api.example.com/users".into(),
        None,
        14,
    );
    assert_eq!(state.network_snapshot().len(), 1);
    assert_eq!(state.network_snapshot()[0].phase, NetworkPhase::Pending);

    state.ingest_network_response(1, 200, 42, Some("{\"ok\":true}".into()), 1);
    let snap = state.network_snapshot();
    assert_eq!(snap.len(), 1);
    assert_eq!(snap[0].phase, NetworkPhase::Complete);
    assert_eq!(snap[0].status_code, Some(200));
    assert_eq!(snap[0].latency_ms, Some(42));
    assert!(!snap[0].is_error());

    // A response whose request was never retained must not create a record.
    state.ingest_network_response(99, 200, 1, None, 1);
    assert_eq!(state.network_snapshot().len(), 1);
}

#[test]
fn handle_telemetry_feeds_network_log() {
    // The HTTP-capability telemetry must reach the network log through the
    // single `handle_telemetry` ingest path (not a separate call site).
    let state = DevToolsState::new();
    state.handle_telemetry(EnrichedTelemetryEvent::NetworkRequest {
        request_id: 5,
        method: "POST".into(),
        url: "https://api.example.com/login".into(),
        body: Some("u=1".into()),
        capability_id: 14,
        source_span: None,
    });
    state.handle_telemetry(EnrichedTelemetryEvent::NetworkResponse {
        request_id: 5,
        status_code: 201,
        latency_ms: 17,
        body: None,
        result_kind: 1,
        source_span: None,
    });
    let snap = state.network_snapshot();
    assert_eq!(snap.len(), 1);
    assert_eq!(snap[0].method, "POST");
    assert_eq!(snap[0].status_code, Some(201));
}

#[test]
fn ingest_perf_record_stores_parsed_metric_record() {
    // A `PerfRecord` telemetry event carries the verbatim `MetricRecord`
    // JSON; ingestion must parse it and expose it for the flamegraph.
    use flux_perf_harness::{LatencyMs, MetricKind, MetricRecord, MetricSample, Scenario};
    let rec = MetricRecord::new(
        Scenario::AndroidDeclarativeDev,
        MetricKind::NodeMutation,
        50,
        vec![MetricSample::latency(LatencyMs::from_raw(1.5))],
    );
    let json = rec.to_json().expect("serialize record");

    let state = DevToolsState::new();
    assert!(state.ingest_perf_record(&json));
    assert_eq!(state.perf_record_count(), 1);
    let stored = &state.perf_records()[0];
    assert_eq!(stored.scenario, Scenario::AndroidDeclarativeDev);
    assert_eq!(stored.kind, MetricKind::NodeMutation);
    assert_eq!(stored.p95().map(|l| l.as_f64()), Some(1.5));
}

#[test]
fn ingest_perf_record_rejects_malformed_json() {
    let state = DevToolsState::new();
    assert!(!state.ingest_perf_record("not valid json"));
    assert_eq!(state.perf_record_count(), 0);
}

#[test]
fn handle_telemetry_perf_record_event_feeds_flamegraph() {
    // End-to-end through the public handle_telemetry path (the wire client
    // routes every event here). A PerfRecord event must populate perf_records.
    use flux_perf_harness::{LatencyMs, MetricKind, MetricRecord, MetricSample, Scenario};
    let rec = MetricRecord::new(
        Scenario::LoopbackE2e,
        MetricKind::SaveToPhoton,
        50,
        vec![MetricSample::latency(LatencyMs::from_raw(42.0))],
    );
    let json = rec.to_json().expect("serialize record");
    let event = EnrichedTelemetryEvent::PerfRecord { json };
    let state = DevToolsState::new();
    state.handle_telemetry(event);
    assert_eq!(state.perf_record_count(), 1);
}
