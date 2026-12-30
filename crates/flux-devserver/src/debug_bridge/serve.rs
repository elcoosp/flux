//! The DevTools bridge accept loop: the only I/O path in the bridge.
//!
//! Split out of `router.rs` (FLUX-088): [`super::router::DevToolsRouter`] is
//! the pure fan-out core (no network state, unit-tested directly) and this
//! module is the WebSocket boundary that feeds it — accepting DevTools
//! clients on [`DEFAULT_DEVTOOLS_PORT`], replaying the snapshot-on-connect
//! state, and forwarding inbound frames into the router.

use flux_ir_serde::{
    DebugCommandFrame, PROTOCOL_VERSION, TaggedHostAnnounceFrame, TaggedTelemetryFrame,
};
use futures_util::{SinkExt, StreamExt};
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;

use super::router::DevToolsRouter;

/// Default DevTools WebSocket port (spec §4.1).
pub const DEFAULT_DEVTOOLS_PORT: u16 = 7333;

/// Accepts DevTools WebSocket clients on `addr`, enriching host telemetry and
/// forwarding it to every client while relaying `DebugCommand`s to `host_sink`.
///
/// Each accepted `Telemetry` frame is enriched via `source_map` and broadcast;
/// each `DebugCommand` frame is sent to `host_sink`. The returned task runs
/// until the listener errors. This is the only I/O path in the bridge.
///
/// `token` gates the WebSocket upgrade: when `Some`, the client must present
/// a matching `?token=<value>` query parameter, otherwise the connection is
/// rejected with HTTP 401 (audit P2.3).
pub async fn serve_devtools(
    addr: std::net::SocketAddr,
    router: std::sync::Arc<parking_lot::Mutex<DevToolsRouter>>,
    token: Option<String>,
) -> Result<(), Box<dyn std::error::Error + Send + Sync + 'static>> {
    let listener = tokio::net::TcpListener::bind(addr).await?;
    loop {
        let (stream, peer) = listener.accept().await?;

        // Audit P2.3: the WS upgrade is spawned per-connection so a silent
        // client cannot block the accept loop or any other session.
        let router = router.clone();
        let token = token.clone();
        tokio::spawn(async move {
            let upgraded = tokio_tungstenite::accept_hdr_async_with_config(
                stream,
                |req: &tokio_tungstenite::tungstenite::handshake::server::Request, response| {
                    // Audit P2.3: validate `?token=` query param at upgrade
                    // time. A mismatch rejects the connection with HTTP 401
                    // before the WebSocket is established, so the client never
                    // subscribes to telemetry.
                    if let Some(expected) = &token {
                        let query = req.uri().query().unwrap_or("");
                        if !query.contains(&format!("token={expected}")) {
                            // Build a 401 rejection response. Use `None` body
                            // to keep the error variant small (clippy).
                            let err = tokio_tungstenite::tungstenite::handshake::server::Response::builder()
                                .status(401)
                                .header("Content-Length", "0")
                                .header("Connection", "close")
                                .body(None)
                                .unwrap();
                            return Err(err);
                        }
                    }
                    Ok(response)
                },
                Some(WebSocketConfig::default()),
            )
            .await;
            let Ok(ws) = upgraded else {
                tracing::warn!(%peer, "devtools: handshake failed");
                return;
            };
            let (writer, reader) = ws.split();
            // Subscribe this connection; the returned receiver drives its
            // outbound stream. Dropped connections are pruned by route_telemetry.
            let sub_rx = router.lock().subscribe_devtools();
            let host_rx = router.lock().subscribe_host_announce();
            // Replay every cached host identity so a freshly-connected DevTools
            // learns which devices are streaming even when they announced
            // before it subscribed (FLUX-039, per-id map per ADR-0062), and the
            // most recent telemetry batch so it shows the current tree
            // immediately — every replayed frame tagged with its origin.
            let mut replay: Vec<Vec<u8>> = Vec::new();
            for announce in router.lock().replay_announces() {
                replay.push(announce.to_bytes());
            }
            for (host_id, event) in router.lock().replay_last() {
                let frame = TaggedTelemetryFrame {
                    version: PROTOCOL_VERSION,
                    host_id,
                    event_count: 1,
                    events: vec![event],
                };
                replay.push(frame.to_bytes());
            }
            spawn_outbound(writer, sub_rx, host_rx, replay);
            spawn_inbound(reader, router);
        });
    }
}

/// Outbound: tagged enriched telemetry events AND tagged host-identity frames
/// share a single sink (a `SplitSink` is not `Clone`, so we `select!` over
/// both receivers in one task that owns `writer`). First drains the
/// snapshot-on-connect `replay` batch, then streams live frames until either
/// receiver closes or the client disconnects. Every frame carries its
/// originating host id (ADR-0062).
fn spawn_outbound<S>(
    mut writer: futures_util::stream::SplitSink<
        tokio_tungstenite::WebSocketStream<S>,
        tokio_tungstenite::tungstenite::Message,
    >,
    mut sub_rx: tokio::sync::mpsc::Receiver<(u32, flux_ir_serde::EnrichedTelemetryEvent)>,
    mut host_rx: tokio::sync::mpsc::Receiver<TaggedHostAnnounceFrame>,
    replay: Vec<Vec<u8>>,
) where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
{
    tokio::spawn(async move {
        for bytes in replay {
            if writer
                .send(tokio_tungstenite::tungstenite::Message::Binary(
                    bytes.into(),
                ))
                .await
                .is_err()
            {
                return;
            }
        }
        loop {
            tokio::select! {
                event = sub_rx.recv() => {
                    let Some((host_id, event)) = event else { break };
                    let frame = TaggedTelemetryFrame {
                        version: PROTOCOL_VERSION,
                        host_id,
                        event_count: 1,
                        events: vec![event],
                    };
                    if writer
                        .send(tokio_tungstenite::tungstenite::Message::Binary(
                            frame.to_bytes().into(),
                        ))
                        .await
                        .is_err()
                    {
                        break;
                    }
                }
                announce = host_rx.recv() => {
                    let Some(announce) = announce else { break };
                    if writer
                        .send(tokio_tungstenite::tungstenite::Message::Binary(
                            announce.to_bytes().into(),
                        ))
                        .await
                        .is_err()
                    {
                        break;
                    }
                }
            }
        }
    });
}

/// Inbound: telemetry → enrich+broadcast; commands → host.
/// No request URL or body snippets are captured in telemetry (spec
/// §4.2 carries only IDs and spans); this path forwards raw events
/// to the router for enrichment, never persisting client request
/// metadata.
///
/// SECURITY (audit §6.1): DevTools clients may only send
/// `DebugCommand`s. The previous loop re-broadcast any inbound
/// `TelemetryFrame` to every other DevTools client as if the host
/// had emitted it — any client that could reach the (default
/// unauthenticated) DevTools port could inject fake VM steps, view
/// mutations and perf records into someone else's session.
///
/// The trust model: telemetry flows host → server → DevTools;
/// commands flow DevTools → server → host. Reject anything that is
/// not a `DebugCommand` and never touch `route_telemetry` here.
fn spawn_inbound<S>(
    mut reader: futures_util::stream::SplitStream<tokio_tungstenite::WebSocketStream<S>>,
    router: std::sync::Arc<parking_lot::Mutex<DevToolsRouter>>,
) where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
{
    tokio::spawn(async move {
        while let Some(msg) = reader.next().await {
            let Ok(msg) = msg else { continue };
            let bytes = match &msg {
                tokio_tungstenite::tungstenite::Message::Binary(b) => b,
                _ => continue,
            };
            match DebugCommandFrame::from_bytes(bytes) {
                Some(frame) => {
                    // `DebugCommandFrame` wraps a `DebugCommand` plus
                    // an echo `command_id`. `route_command` takes the
                    // inner command; the id is a client-side receipt
                    // handle the host reconstructs when it replies.
                    if !router.lock().route_command(frame.command) {
                        tracing::debug!("devtools: host gone; command dropped");
                    }
                }
                None => {
                    tracing::debug!(
                        len = bytes.len(),
                        "devtools: non-command frame dropped (spoofing defense)"
                    );
                }
            }
        }
    });
}
