//! The span-enriched telemetry event union (ADR-0039 / Phase 3).
//!
//! The server → DevTools payload: a raw [`TelemetryEvent`](super::event::
//! TelemetryEvent) paired with the `.flux` source span the dev server
//! resolved for it. The union codec lives in [`super::enriched_codec`]; the
//! raw → enriched re-wrapping helpers live in [`super::enrich`].

use flux_syntax::{EffectId, NodeId, SignalId, Span, Value};

use super::Registers;
use super::core::Rect;

/// Enriched telemetry: a raw [`TelemetryEvent`](super::event::TelemetryEvent)
/// paired with the `.flux` source span the dev server resolved for it
/// (ADR-0039 / Phase 3).
///
/// `VmStep` and `ViewMutation` carry a `source_span`; `SignalWrite` and
/// `HandlerInvocation` are enriched with the span of the signal/handler they
/// reference. Events the server cannot resolve a span for carry `None`.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum EnrichedTelemetryEvent {
    /// A VM step, enriched with the source span of its bytecode offset.
    VmStep {
        /// Instruction pointer the instruction was fetched at.
        bytecode_offset: u32,
        /// Opcode byte of the executed instruction.
        opcode: u8,
        /// Snapshot of registers r0–r15 after the step.
        registers: Registers,
        /// Remaining gas after the step.
        gas_remaining: u32,
        /// `.flux` source span of the instruction, if resolvable.
        source_span: Option<Span>,
    },
    /// A signal write, enriched with the signal's declaration span.
    SignalWrite {
        /// Signal cell that changed.
        signal_id: SignalId,
        /// Pre-write value.
        old_value: Value,
        /// Post-write value.
        new_value: Value,
        /// Effect IDs triggered by the write.
        triggered_effect_ids: Vec<EffectId>,
        /// `.flux` source span of the signal declaration, if resolvable.
        source_span: Option<Span>,
    },
    /// A view mutation, enriched with the node's source span.
    ViewMutation {
        /// IR node backing the native view.
        node_id: NodeId,
        /// Platform-native view handle.
        native_view_id: u64,
        /// Parent IR node id (the DevTools rebuilds the tree from this).
        parent_id: NodeId,
        /// `0`=Add, `1`=Remove, `2`=Update, `3`=Layout.
        mutation_kind: u8,
        /// New layout frame when the mutation carries one.
        frame: Option<Rect>,
        /// `.flux` source span of the node, if resolvable.
        source_span: Option<Span>,
        /// Resolved component/adapter name (e.g. `Row`, `Button`), for DevTools labels.
        component_name: String,
    },
    /// A handler invocation, enriched with the handler's source span.
    HandlerInvocation {
        /// Handler that ran.
        handler_id: u32,
        /// `true` = started, `false` = finished.
        is_start: bool,
        /// Gas consumed; present only on finish.
        gas_used: Option<u32>,
        /// `.flux` source span of the handler, if resolvable.
        source_span: Option<Span>,
    },
    /// An outbound HTTP request (FLUX-047), enriched (the network inspector
    /// pairs it with its [`NetworkResponse`](Self::NetworkResponse)). Enrichment
    /// carries no source span for now (a future phase may attach the `.flux`
    /// `Http.fetch` call site); the variant stays field-compatible with the raw
    /// [`TelemetryEvent::NetworkRequest`](super::event::TelemetryEvent::
    /// NetworkRequest).
    NetworkRequest {
        /// Stable per-request id.
        request_id: u32,
        /// HTTP method.
        method: String,
        /// Fully-qualified request URL.
        url: String,
        /// Optional request body snippet (truncated).
        body: Option<String>,
        /// Opaque capability id that issued the request.
        capability_id: u32,
        /// `.flux` source span of the `Http.fetch` call, if resolvable.
        source_span: Option<Span>,
    },
    /// A resolved HTTP response (FLUX-047), enriched.
    NetworkResponse {
        /// The request id this response answers.
        request_id: u32,
        /// HTTP status code.
        status_code: u16,
        /// Latency in milliseconds.
        latency_ms: u32,
        /// Optional response body snippet (truncated).
        body: Option<String>,
        /// `0`=Pending, `1`=Ready, `2`=Error (cell state, ADR-0044).
        result_kind: u8,
        /// `.flux` source span of the `Http.fetch` call, if resolvable.
        source_span: Option<Span>,
    },
    /// A render-perf harness `MetricRecord` (PRD-J / FLUX-059) — the DevTools
    /// timeline/flamegraph data source. Carries the verbatim `MetricRecord` JSON
    /// produced by `flux_perf_harness::MetricRecord::to_json`; the DevTools
    /// consumes it directly, so no new wire field is introduced. `PerfRecord`
    /// has no source span (it is not tied to a `.flux` location).
    PerfRecord {
        /// The verbatim `MetricRecord` JSON emitted by the harness.
        json: String,
    },
}
