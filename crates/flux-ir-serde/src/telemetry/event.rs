//! The raw host → server telemetry event union (ADR-0039, Appendix D §D.12).
//!
//! A [`TelemetryEvent`] is one debug observation streamed out of the host VM /
//! signal graph / reconciler on the `0x10` frame. The wire union codec lives
//! in [`super::event_codec`]; this module owns the type, its tag bytes, and
//! the constructors.

use flux_syntax::{EffectId, NodeId, SignalId, Value};

use super::Registers;

/// Tag byte for [`TelemetryEvent::VmStep`].
pub(crate) const EVENT_VM_STEP: u8 = 0x01;
/// Tag byte for [`TelemetryEvent::SignalWrite`].
pub(crate) const EVENT_SIGNAL_WRITE: u8 = 0x02;
/// Tag byte for [`TelemetryEvent::ViewMutation`].
pub(crate) const EVENT_VIEW_MUTATION: u8 = 0x03;
/// Tag byte for [`TelemetryEvent::HandlerInvocation`].
pub(crate) const EVENT_HANDLER_INVOCATION: u8 = 0x04;
/// Tag byte for [`TelemetryEvent::NetworkRequest`].
pub(crate) const EVENT_NETWORK_REQUEST: u8 = 0x05;
/// Tag byte for [`TelemetryEvent::NetworkResponse`].
pub(crate) const EVENT_NETWORK_RESPONSE: u8 = 0x06;
/// Tag byte for [`TelemetryEvent::PerfRecord`].
pub(crate) const EVENT_PERF_RECORD: u8 = 0x07;

/// A debug telemetry event emitted by the host runtime.
///
/// Each variant is length-prefixed and encoded as a union (tag byte + fields)
/// so the decoder can skip unknown variants without desync. The host emits raw
/// IDs (`bytecode_offset`, `NodeId`); source-span enrichment happens
/// server-side (ADR-0039 / Phase 3), so the wire payload stays tiny.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum TelemetryEvent {
    /// Emitted after each VM instruction executes.
    VmStep {
        /// Instruction pointer the instruction was fetched at.
        bytecode_offset: u32,
        /// Opcode byte of the executed instruction.
        opcode: u8,
        /// Snapshot of registers r0–r15 after the step.
        registers: Registers,
        /// Remaining gas after the step.
        gas_remaining: u32,
    },
    /// Emitted when a signal's value changes.
    SignalWrite {
        /// Signal cell that changed.
        signal_id: SignalId,
        /// Pre-write value (or `Value::Null` if uninitialized).
        old_value: Value,
        /// Post-write value.
        new_value: Value,
        /// Effect IDs triggered by the write (SolidJS-style dependents).
        triggered_effect_ids: Vec<EffectId>,
    },
    /// Emitted when the reconciler mutates a native view.
    ViewMutation {
        /// IR node backing the native view.
        node_id: NodeId,
        /// Platform-native view handle (opaque u64; resolved by the host only).
        native_view_id: u64,
        /// Parent IR node id, so the DevTools can rebuild the component-tree
        /// hierarchy. `0` only when the node is the tree root.
        parent_id: NodeId,
        /// `0`=Add, `1`=Remove, `2`=Update, `3`=Layout.
        mutation_kind: u8,
        /// New layout frame when the mutation carries one.
        frame: Option<super::Rect>,
        /// Resolved component/adapter name (e.g. `Row`, `Button`), for DevTools labels.
        component_name: String,
    },
    /// Emitted when a handler starts or finishes.
    HandlerInvocation {
        /// Handler that ran.
        handler_id: u32,
        /// `true` = started, `false` = finished.
        is_start: bool,
        /// Gas consumed; present only on finish (`is_start == false`).
        gas_used: Option<u32>,
    },
    /// Emitted when the HTTP capability (FLUX-047) issues a request, so the
    /// DevTools network inspector (FLUX-060) can show outbound traffic. Carries
    /// the method, URL, latency-sensitive metadata, and (optionally) a request
    /// body snippet — never the full body, to keep the telemetry frame small.
    NetworkRequest {
        /// Stable per-request id so the matching [`NetworkResponse`](Self::NetworkResponse)
        /// can be correlated (a response with no matching request is a protocol error).
        request_id: u32,
        /// HTTP method, e.g. `GET`, `POST`.
        method: String,
        /// Fully-qualified request URL.
        url: String,
        /// Optional request body snippet (truncated). `None` for GET/HEAD.
        body: Option<String>,
        /// Opaque capability id that issued the request (diagnostics: which
        /// `Http.fetch` call), carried as a u32 wire value.
        capability_id: u32,
    },
    /// Emitted when a pending HTTP request resolves, so the inspector can pair
    /// it with its [`NetworkRequest`](Self::NetworkRequest) and show status,
    /// latency, and a response snippet.
    NetworkResponse {
        /// The request id this response answers.
        request_id: u32,
        /// HTTP status code (e.g. `200`, `404`).
        status_code: u16,
        /// Latency in milliseconds, measured host-side from send to resolve.
        latency_ms: u32,
        /// Optional response body snippet (truncated). `None` for empty bodies.
        body: Option<String>,
        /// `0`=Pending, `1`=Ready, `2`=Error (cell state, ADR-0044). A `2` with a
        /// `body` snippet carries the error text instead of a payload.
        result_kind: u8,
    },
    /// Emitted when the render-perf harness (PRD-J / FLUX-059) reports a
    /// `MetricRecord` — the timeline/flamegraph data source in the DevTools.
    /// The full record travels as the stable JSON produced by
    /// `flux_perf_harness::MetricRecord::to_json` (the harness's canonical,
    /// parseable document — PRD-J Implementation Decisions), so no new wire
    /// *field* is introduced: the DevTools consumes the record verbatim.
    PerfRecord {
        /// The verbatim `MetricRecord` JSON emitted by the harness.
        json: String,
    },
}

impl TelemetryEvent {
    /// Builds a [`PerfRecord`](Self::PerfRecord) telemetry event carrying the
    /// verbatim `MetricRecord` JSON produced by `flux_perf_harness::
    /// MetricRecord::to_json`. This is the single helper the dev server / harness
    /// uses to emit a render-perf record onto the `0x10` telemetry frame (FLUX-059
    /// / PRD-J) without introducing a new wire field — the record travels as the
    /// harness's canonical, parseable JSON document.
    #[must_use]
    pub fn perf_record(json: impl Into<String>) -> Self {
        Self::PerfRecord { json: json.into() }
    }
}
