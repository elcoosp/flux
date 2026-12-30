//! Host-frame handlers for one client session: dispatching host frames
//! (await-suspend, intern-string, dispatch-report) to the shared pipeline.

use std::sync::Arc;

use super::handshake::{blocking, handle_hello};
use crate::dispatch::FRAME_DISPATCH_REPORT;
use crate::error::Diagnostic;
use crate::server::Shared;

pub(super) async fn handle_host_frame(
    bytes: &[u8],
    shared: &Arc<Shared>,
    host_id: &mut Option<u32>,
) -> Vec<Vec<u8>> {
    // A host dispatch report is a separate frame type from `Hello`; route it
    // before the handshake check because a host may report dispatches at any
    // time after connecting.
    match bytes.get(5).copied() {
        Some(FRAME_DISPATCH_REPORT) => {
            handle_dispatch_report(bytes, shared).await;
            Vec::new()
        }
        // Brittleness 4a: the host asks for a canonical `StringId` instead of
        // synthesising one locally.
        Some(flux_ir_serde::FRAME_INTERN_STRING) => handle_intern_string(bytes, shared)
            .await
            .into_iter()
            .collect(),
        Some(flux_ir_serde::FRAME_HELLO) => {
            let outcome = handle_hello(bytes, shared).await;
            *host_id = outcome.host_id;
            outcome.reply.into_iter().collect()
        }
        // Host telemetry (spec §4.1): the iOS/Android host ships `Telemetry`
        // (`0x10`) frames over the same patch-channel WebSocket the Simulator
        // can reach (`:7331`), since the Simulator does not forward a separate
        // `:7333` device→server socket. Route them through the shared router so
        // every connected DevTools app receives them, tagged with this
        // connection's server-assigned id (ADR-0062 / FLUX-061).
        Some(flux_ir_serde::FRAME_TELEMETRY) => {
            match flux_ir_serde::TelemetryFrame::from_bytes(bytes) {
                Some(frame) => {
                    for event in &frame.events {
                        shared
                            .devtools_router
                            .lock()
                            .route_telemetry(event, *host_id);
                    }
                    Vec::new()
                }
                None => Vec::new(),
            }
        }
        // Roadmap Phase 2: the host parked a handler on a pending result cell.
        // The server owns the resumption, so it replies with `Resume` as soon as
        // the cell settles (immediately, when it settled first).
        Some(flux_ir_serde::FRAME_AWAIT_SUSPEND) => {
            handle_await_suspend(bytes, shared).into_iter().collect()
        }
        Some(flux_ir_serde::FRAME_HEARTBEAT) => Vec::new(),
        // An unknown frame type is a protocol/version mismatch, not noise:
        // silently dropping it is what makes a host built against a different
        // protocol version look like an inexplicably dead channel. Log it and
        // tell the host (roadmap Phase 5).
        other => {
            let tag = other.unwrap_or_default();
            tracing::warn!(
                frame_type = format!("{tag:#04x}"),
                len = bytes.len(),
                "unknown host frame type; host/server protocol versions may disagree"
            );
            let shared = Arc::clone(shared);
            let diagnostic = unknown_frame(tag);
            blocking(move || shared.pipeline.lock().error_frame(&diagnostic))
                .await
                .into_iter()
                .collect()
        }
    }
}

/// Handles a host `AwaitSuspend`, returning a `Resume` frame when the awaited
/// cell has already settled.
pub(super) fn handle_await_suspend(bytes: &[u8], shared: &Arc<Shared>) -> Option<Vec<u8>> {
    match shared.async_bridge.lock().on_await_suspend(bytes) {
        Ok(resume) => resume,
        Err(error) => {
            tracing::warn!(?error, "malformed AwaitSuspend frame from host");
            None
        }
    }
}

/// Diagnostic for a frame type this server does not implement.
pub(super) fn unknown_frame(tag: u8) -> Diagnostic {
    Diagnostic::new(
        format!(
            "unknown wire frame type {tag:#04x}: this dev server implements protocol version {}. \
             Rebuild the host app against the current Flux version so both sides agree on the \
             frame set (Appendix D §D.12).",
            flux_ir_serde::PROTOCOL_VERSION
        ),
        None,
    )
}

/// Handles an `InternString` request (brittleness 4a).
///
/// Interns the payload into the server's canonical string table — shared across
/// every session through the pipeline mutex — and replies with a
/// `StringInterned` frame carrying an id below
/// [`flux_ir_serde::STRING_ID_CANONICAL_CEILING`]. A non-UTF-8 or over-long
/// payload is a protocol violation: it is logged and dropped rather than
/// answered with a bogus id.
pub(super) async fn handle_intern_string(bytes: &[u8], shared: &Arc<Shared>) -> Option<Vec<u8>> {
    use flux_ir_serde::{Frame, StringInternedFrame};
    let request = Frame::from_intern_string_bytes(bytes)?;
    let Some(text) = request.as_str() else {
        tracing::warn!(
            len = request.len,
            "dropped InternString frame with a non-UTF-8 payload"
        );
        return None;
    };
    // Audit P2.1: intern_string is cheap and does not block; still route it
    // through spawn_blocking to avoid holding the reactor on the std Mutex.
    let text_owned = text.to_owned();
    let shared_req = Arc::clone(shared);
    let id = blocking(move || shared_req.pipeline.lock().intern_string(&text_owned)).await?;
    tracing::debug!(id, text, "interned host string");
    Some(StringInternedFrame::new(id).to_bytes())
}

/// Handles a host→server dispatch report (ADR-0027 Phase 2).
///
/// Decodes the report and asks the pipeline for the minimal-patch `Delta`. When
/// the pipeline returns `None` (index inactive → degrade to coarse frame, or the
/// written signal has no dependents → `noop_dispatch`), nothing is shipped.
/// Otherwise the `Delta` is fanned out to every connected host.
pub(super) async fn handle_dispatch_report(bytes: &[u8], shared: &Arc<Shared>) {
    let report = match crate::dispatch::DispatchReport::from_bytes(bytes) {
        Some(report) => report,
        None => {
            tracing::warn!(bytes = bytes.len(), "dropped malformed dispatch report");
            return;
        }
    };
    // Audit P2.1: handle_dispatch_report acquires the pipeline std Mutex and
    // may re-diff/reconcile — route through spawn_blocking to keep the I/O
    // reactor free.
    let shared_req = Arc::clone(shared);
    if let Some(frame) = blocking(move || shared_req.pipeline.lock().handle_dispatch_report(report))
        .await
        .flatten()
    {
        shared.broadcast(frame);
        tracing::debug!(handler = ?report.handler_id, "shipped minimal dispatch delta");
    }
}
