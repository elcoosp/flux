//! WebSocket client for the DevTools channel (spec §5.3, §4.3).
//!
//! Connects to the dev server's `:7333` DevTools endpoint, decodes incoming
//! `Telemetry` frames into [`EnrichedTelemetryEvent`]s (enrichment happens
//! server-side, ADR-0039), and feeds them into [`DevToolsState`]. Outgoing
//! `DebugCommand` frames are serialized and sent to the server, which forwards
//! them to the host (spec §4.3).
//!
//! The decode/dispatch step ([`ingest_message`]) is pure and unit-tested; the
//! `connect` loop is the only async I/O path.

use std::sync::Arc;

use anyhow::Context as _;
use flux_ir_serde::{
    DebugCommand, DebugCommandFrame, EnrichedTelemetryEvent, EnrichedTelemetryFrame,
    TaggedHostAnnounceFrame, TaggedTelemetryFrame, enrich_telemetry,
};
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async, tungstenite::Message};

use crate::state::DevToolsState;

/// Default DevTools WebSocket port (spec §4.1).
pub const DEFAULT_DEVTOOLS_PORT: u16 = 7333;

/// Decodes one server message and applies it to `state`.
///
/// Only `Telemetry` frames advance the timeline; other message kinds (text
/// pings, close) are ignored. Malformed telemetry frames are logged and
/// skipped rather than crashing the client (AGENTS.md: never panic in prod).
///
/// The server enriches events with source spans before sending (Phase 3), so
/// the decoded payloads are [`EnrichedTelemetryEvent`]s. A raw `Telemetry`
/// frame (host → server shape) is also accepted and enriched client-side with
/// no span, so the same decoder handles both.
///
/// Returns the number of telemetry events ingested.
pub fn ingest_message(state: &DevToolsState, message: &Message) -> usize {
    let Message::Binary(bytes) = message else {
        return 0;
    };
    // Multi-device first (ADR-0062): a tagged telemetry batch routes every
    // event into the session of the connection that emitted it, and a tagged
    // announce resolves that connection's identity. Both take precedence over
    // the legacy single-host kinds below.
    if let Some(frame) = TaggedTelemetryFrame::from_bytes(bytes) {
        let count = frame.events.len();
        for event in frame.events {
            state.handle_telemetry_for(frame.host_id, event);
        }
        return count;
    }
    if let Some(announce) = TaggedHostAnnounceFrame::from_bytes(bytes) {
        state.set_host_tagged(
            announce.host_id,
            crate::state::HostInfo {
                platform: announce.platform,
                device: announce.device,
                capabilities: announce.capabilities,
            },
        );
        return 0;
    }
    // Try the enriched (server → DevTools) frame first, then fall back to a raw
    // host-style frame enriched client-side.
    let events: Vec<EnrichedTelemetryEvent> = match EnrichedTelemetryFrame::from_bytes(bytes) {
        Some(frame) => frame.events,
        None => match flux_ir_serde::TelemetryFrame::from_bytes(bytes) {
            Some(frame) => frame.events.into_iter().map(enrich_telemetry).collect(),
            None => {
                // Not a telemetry frame: maybe the server is announcing the host
                // identity (platform/device) so the UI can show which device
                // streams. Apply it and bail (no timeline events this frame).
                if let Some(announce) = flux_ir_serde::HostAnnounceFrame::from_bytes(bytes) {
                    state.set_host(crate::state::HostInfo {
                        platform: announce.platform,
                        device: announce.device,
                        capabilities: announce.capabilities,
                    });
                    return 0;
                }
                tracing::warn!(bytes = bytes.len(), "dropping unparseable telemetry frame");
                return 0;
            }
        },
    };
    let count = events.len();
    for event in events {
        state.handle_telemetry(event);
    }
    count
}

/// Serializes a [`DebugCommand`] into a `DebugCommand` frame for sending to the
/// server (which forwards it to the host). `command_id` is echoed by the host.
#[must_use]
pub fn encode_command(command_id: u32, command: DebugCommand) -> Vec<u8> {
    DebugCommandFrame::new(command_id, command).to_bytes()
}

/// Connects to the dev server's DevTools endpoint and returns the live
/// WebSocket stream. Callers drive [`ingest_message`] on each binary message
/// (or use [`run_ingest_loop`]) and send [`DebugCommand`]s via
/// [`encode_command`].
///
/// # Errors
///
/// Returns an error if the WebSocket handshake fails.
pub async fn connect(addr: &str) -> anyhow::Result<WebSocketStream<MaybeTlsStream<TcpStream>>> {
    let url = format!("ws://{addr}/devtools");
    let request = url
        .into_client_request()
        .context("building DevTools ws request")?;
    let (stream, _response) = connect_async(request)
        .await
        .context("DevTools websocket handshake")?;
    Ok(stream)
}

/// Runs the telemetry ingest loop on `stream` until the connection closes,
/// applying every decoded frame to `state`. Returns when the socket ends.
///
/// # Errors
///
/// Returns an error if a read fails fatally (the loop otherwise tolerates
/// individual malformed frames via [`ingest_message`]).
pub async fn run_ingest_loop(
    mut stream: WebSocketStream<MaybeTlsStream<TcpStream>>,
    state: Arc<DevToolsState>,
) -> anyhow::Result<()> {
    use futures_util::StreamExt;
    while let Some(msg) = stream.next().await {
        match msg {
            Ok(message) => {
                let n = ingest_message(&state, &message);
                if n > 0 {
                    tracing::debug!(events = n, "ingested telemetry");
                }
            }
            Err(e) => {
                tracing::warn!(%e, "DevTools ws read error");
                break;
            }
        }
    }
    Ok(())
}

// ── tests ────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests;
