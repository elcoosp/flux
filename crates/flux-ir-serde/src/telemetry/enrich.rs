//! Raw → enriched telemetry re-wrapping (ADR-0039 / Phase 3).
//!
//! The dev server enriches each raw host event with the `.flux` source span
//! it resolved (or `None` when unresolvable) before re-broadcasting it to
//! DevTools clients on the enriched `0x10` frame.

use flux_syntax::Span;

use super::enriched::EnrichedTelemetryEvent;
use super::event::TelemetryEvent;

/// Re-wraps a raw [`TelemetryEvent`] as an [`EnrichedTelemetryEvent`] with no
/// source span. The dev server attaches spans via [`enrich_with_span`] (which
/// calls this then overrides the span field); this no-span variant is the
/// client-side fallback when the server has not yet resolved a mapping.
///
/// [`enrich_with_span`]: crate::telemetry::enrich_with_span
#[must_use]
pub fn enrich_telemetry(event: TelemetryEvent) -> EnrichedTelemetryEvent {
    match event {
        TelemetryEvent::VmStep {
            bytecode_offset,
            opcode,
            registers,
            gas_remaining,
        } => EnrichedTelemetryEvent::VmStep {
            bytecode_offset,
            opcode,
            registers,
            gas_remaining,
            source_span: None,
        },
        TelemetryEvent::SignalWrite {
            signal_id,
            old_value,
            new_value,
            triggered_effect_ids,
        } => EnrichedTelemetryEvent::SignalWrite {
            signal_id,
            old_value,
            new_value,
            triggered_effect_ids,
            source_span: None,
        },
        TelemetryEvent::ViewMutation {
            node_id,
            native_view_id,
            parent_id,
            mutation_kind,
            frame,
            component_name,
        } => EnrichedTelemetryEvent::ViewMutation {
            node_id,
            native_view_id,
            parent_id,
            mutation_kind,
            frame,
            source_span: None,
            component_name,
        },
        TelemetryEvent::HandlerInvocation {
            handler_id,
            is_start,
            gas_used,
        } => EnrichedTelemetryEvent::HandlerInvocation {
            handler_id,
            is_start,
            gas_used,
            source_span: None,
        },
        TelemetryEvent::NetworkRequest {
            request_id,
            method,
            url,
            body,
            capability_id,
        } => EnrichedTelemetryEvent::NetworkRequest {
            request_id,
            method,
            url,
            body,
            capability_id,
            source_span: None,
        },
        TelemetryEvent::NetworkResponse {
            request_id,
            status_code,
            latency_ms,
            body,
            result_kind,
        } => EnrichedTelemetryEvent::NetworkResponse {
            request_id,
            status_code,
            latency_ms,
            body,
            result_kind,
            source_span: None,
        },
        TelemetryEvent::PerfRecord { json } => EnrichedTelemetryEvent::PerfRecord { json },
    }
}

/// Enriches a raw [`TelemetryEvent`] with a resolved source `span`, falling back
/// to [`enrich_telemetry`] (no span) when `span` is `None`. Used by the dev
/// server bridge (Phase 3) once it has resolved the `.flux` source location.
#[must_use]
pub fn enrich_with_span(event: TelemetryEvent, span: Option<Span>) -> EnrichedTelemetryEvent {
    let mut enriched = enrich_telemetry(event);
    match &mut enriched {
        EnrichedTelemetryEvent::VmStep { source_span, .. }
        | EnrichedTelemetryEvent::SignalWrite { source_span, .. }
        | EnrichedTelemetryEvent::ViewMutation { source_span, .. }
        | EnrichedTelemetryEvent::HandlerInvocation { source_span, .. }
        | EnrichedTelemetryEvent::NetworkRequest { source_span, .. }
        | EnrichedTelemetryEvent::NetworkResponse { source_span, .. } => *source_span = span,
        // `PerfRecord` carries no source span (it is not tied to a `.flux` location),
        // so there is nothing to enrich.
        EnrichedTelemetryEvent::PerfRecord { .. } => {}
    }
    enriched
}
