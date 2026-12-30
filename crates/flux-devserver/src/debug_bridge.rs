//! DevTools debug bridge (spec §4): the bidirectional telemetry router.
//!
//! The bridge runs alongside the host patch channel and exposes a second
//! WebSocket endpoint (`:7333`) for the gpui DevTools app. It:
//! 1. receives `Telemetry` frames from the host (raw IDs),
//! 2. enriches them with `.flux` source spans via the compiled [`LoweredIr`]
//!    ([`SourceMap`]), and
//! 3. forwards the enriched events to every connected DevTools client.
//!
//! `DebugCommand` frames from DevTools are forwarded back to the host.
//!
//! The enrichment and routing logic here is pure and unit-tested; the network
//! accept loop ([`serve_devtools`]) is the only I/O path.

use std::collections::HashMap;

use flux_ir::LoweredIr;
use flux_ir_serde::{EnrichedTelemetryEvent, TelemetryEvent};
use flux_syntax::{NodeId, Span};
///
/// Built once per successful compile from the [`LoweredIr`] so telemetry can be
/// enriched without re-lowering on every event (spec §4.2).
#[derive(Clone, Debug, Default)]
pub struct SourceMap {
    /// `NodeId` → source span (from the packed arena).
    node_spans: HashMap<NodeId, Span>,
    /// Contiguous bytecode ranges → source span, one entry per closure laid out
    /// sequentially in the shared handler blob (matching Appendix D §D.12).
    closure_spans: Vec<(u32, u32, Span)>,
}

impl SourceMap {
    /// Builds a source map from a compiled [`LoweredIr`].
    #[must_use]
    pub fn from_lowered(ir: &LoweredIr) -> Self {
        let mut node_spans = HashMap::new();
        for id in ir.arena.all_ids() {
            if let Some(span) = ir.arena.span_for_node_id(id) {
                node_spans.insert(id, span);
            }
        }
        // Lay out each closure's bytecode sequentially to model the shared blob
        // offset space, recording the [start, end) window → closure span.
        let mut closure_spans = Vec::new();
        let mut cursor: u32 = 0;
        for closure in ir.closures.values() {
            let start = cursor;
            let end = cursor + closure.bytecode.len() as u32;
            closure_spans.push((start, end, closure.span));
            cursor = end;
        }
        Self {
            node_spans,
            closure_spans,
        }
    }

    /// Resolves a node's source span, if known.
    #[must_use]
    pub fn span_for_node_id(&self, id: NodeId) -> Option<Span> {
        self.node_spans.get(&id).copied()
    }

    /// Resolves a bytecode offset to the span of the closure that contains it.
    #[must_use]
    pub fn span_for_bytecode_offset(&self, offset: u32) -> Option<Span> {
        self.closure_spans
            .iter()
            .find(|(start, end, _)| offset >= *start && offset < *end)
            .map(|(_, _, span)| *span)
    }
}

/// Enriches a raw host [`TelemetryEvent`] with source spans from `map`.
///
/// Variants whose IDs resolve to a span get `Some(span)`; unresolved IDs carry
/// `None` so the DevTools UI can show "no source mapping".
#[must_use]
pub fn enrich(event: &TelemetryEvent, map: &SourceMap) -> EnrichedTelemetryEvent {
    let span = match event {
        TelemetryEvent::VmStep {
            bytecode_offset, ..
        } => map.span_for_bytecode_offset(*bytecode_offset),
        TelemetryEvent::ViewMutation { node_id, .. } => map.span_for_node_id(*node_id),
        TelemetryEvent::SignalWrite { .. } | TelemetryEvent::HandlerInvocation { .. } => None,
        _ => None,
    };
    flux_ir_serde::enrich_with_span(event.clone(), span)
}

/// In-process router for DevTools telemetry/commands (spec §4.3).
///
/// `DevToolsRouter` is the pure routing core: telemetry from the host is
/// enriched and broadcast to every subscribed DevTools client; commands from a
/// DevTools client are forwarded to the host. It holds no network state, so it
/// is unit-tested directly. A separate channel carries
/// [`TaggedHostAnnounceFrame`]s so the DevTools UI learns which device is
/// streaming (the server learns this from the host `Hello` and re-broadcasts
/// it, tagged with the connection's server-assigned id per ADR-0062, to every
/// connected DevTools client).
mod router;

/// The WebSocket accept loop (the bridge's only I/O path); split from
/// `router.rs` under FLUX-088 so the routing core stays pure.
mod serve;

#[cfg(test)]
mod tests;

pub use router::DevToolsRouter;
pub use serve::{DEFAULT_DEVTOOLS_PORT, serve_devtools};
