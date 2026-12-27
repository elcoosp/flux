//! The DevTools WebSocket bridge: the [`DevToolsRouter`] fan-out state and
//! the `serve_devtools` accept loop (the only I/O path in the bridge).

use flux_ir_serde::{
    DebugCommand, EnrichedTelemetryEvent, EnrichedTelemetryFrame, HostAnnounceFrame, TelemetryEvent,
};
use futures_util::{SinkExt, StreamExt};
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;

use crate::debug_bridge::{SourceMap, enrich};

/// `DevToolsRouter` is the pure routing core: telemetry from the host is
/// enriched and broadcast to every subscribed DevTools client; commands from a
/// DevTools client are forwarded to the host. It holds no network state, so it
/// is unit-tested directly. A separate channel carries [`HostAnnounceFrame`]s so
/// the DevTools UI learns which device is streaming (the server learns this from
/// the host `Hello` and re-broadcasts it to every connected DevTools client).
#[derive(Debug)]
pub struct DevToolsRouter {
    source_map: SourceMap,
    /// One sender per connected DevTools client (telemetry stream).
    devtools: Vec<mpsc::Sender<EnrichedTelemetryEvent>>,
    /// One sender per connected DevTools client (host-identity stream).
    host_announce: Vec<mpsc::Sender<HostAnnounceFrame>>,
    /// Where host-bound `DebugCommand`s are forwarded.
    host_command: mpsc::Sender<DebugCommand>,
    /// The most recent enriched telemetry batch, replayed to DevTools clients
    /// that subscribe after it was emitted (snapshot-on-connect, FLUX-039).
    last_enriched: Vec<EnrichedTelemetryEvent>,
    /// The most recent host-identity frame. Replayed to DevTools clients that
    /// subscribe *after* the host announced (the common case: the host connects
    /// at app boot, DevTools launches later) so they learn which device is
    /// streaming instead of showing "awaiting host…" forever.
    last_announce: Option<HostAnnounceFrame>,
}

impl DevToolsRouter {
    /// Creates a router; `host_command` receives every forwarded `DebugCommand`.
    #[must_use]
    pub fn new(source_map: SourceMap, host_command: mpsc::Sender<DebugCommand>) -> Self {
        Self {
            source_map,
            devtools: Vec::new(),
            host_announce: Vec::new(),
            host_command,
            last_enriched: Vec::new(),
            last_announce: None,
        }
    }

    /// Replaces the telemetry-enrichment source map.
    ///
    /// Round-21 fix: the router used to be built once at startup from the
    /// *pre-compile* pipeline, so its [`SourceMap`] stayed empty forever and
    /// every enriched telemetry event resolved to "no source mapping". The
    /// server now rebuilds the map from the last-good tree after each
    /// successful compile and installs it here.
    pub fn set_source_map(&mut self, map: SourceMap) {
        self.source_map = map;
    }

    /// The telemetry-enrichment source map currently installed.
    #[must_use]
    pub fn source_map(&self) -> &SourceMap {
        &self.source_map
    }

    /// Returns the most recent enriched telemetry batch for replay to a freshly
    /// subscribed DevTools client (snapshot-on-connect, FLUX-039).
    #[must_use]
    pub fn replay_last(&self) -> Vec<EnrichedTelemetryEvent> {
        self.last_enriched.clone()
    }

    /// Registers a new DevTools client and returns its event receiver.
    pub fn subscribe_devtools(&mut self) -> mpsc::Receiver<EnrichedTelemetryEvent> {
        let (tx, rx) = mpsc::channel(1024);
        self.devtools.push(tx);
        rx
    }

    /// Registers a new DevTools client for the host-identity stream and returns
    /// its receiver.
    pub fn subscribe_host_announce(&mut self) -> mpsc::Receiver<HostAnnounceFrame> {
        let (tx, rx) = mpsc::channel(1024);
        self.host_announce.push(tx);
        rx
    }

    /// Broadcasts a host-identity frame to all subscribed DevTools clients.
    /// Returns the number of clients reached.
    pub fn announce_host(&mut self, announce: &HostAnnounceFrame) -> usize {
        // Cache it so a DevTools client that subscribes later (after the host
        // already announced) still learns the device identity on connect.
        self.last_announce = Some(announce.clone());
        let mut reached = 0;
        self.host_announce
            .retain(|tx| match tx.try_send(announce.clone()) {
                Ok(()) => {
                    reached += 1;
                    true
                }
                // Disconnected or lagged (Full): evict the slow client.
                Err(_) => false,
            });
        tracing::debug!(reached, "announce_host: broadcast complete");
        reached
    }

    /// Enriches a host telemetry event and broadcasts it to all DevTools clients.
    /// Returns the number of clients reached.
    pub fn route_telemetry(&mut self, event: &TelemetryEvent) -> usize {
        let enriched = enrich(event, &self.source_map);
        // Cache the last enriched batch so a freshly-connected DevTools client
        // can replay the current tree without waiting for the next mutation.
        self.last_enriched.push(enriched.clone());
        if self.last_enriched.len() > 1024 {
            self.last_enriched.drain(0..self.last_enriched.len() - 1024);
        }
        let mut reached = 0;
        self.devtools
            .retain(|tx| match tx.try_send(enriched.clone()) {
                Ok(()) => {
                    reached += 1;
                    true
                }
                // Disconnected or lagged (buffer full): evict the slow client.
                Err(_) => false,
            });
        tracing::debug!(reached, "route_telemetry: broadcast complete");
        reached
    }

    /// Forwards a `DebugCommand` to the host. Returns `false` if the host is gone.
    #[must_use]
    pub fn route_command(&self, command: DebugCommand) -> bool {
        self.host_command.try_send(command).is_ok()
    }
}

/// Default DevTools WebSocket port (spec §4.1).
pub const DEFAULT_DEVTOOLS_PORT: u16 = 7333;

/// Accepts DevTools WebSocket clients on `addr`, enriching host telemetry and
/// forwarding it to every client while relaying `DebugCommand`s to `host_sink`.
///
/// Each accepted `Telemetry` frame is enriched via `source_map` and broadcast;
/// each `DebugCommand` frame is sent to `host_sink`. The returned task runs
/// until the listener errors. This is the only I/O path in the bridge.
///
/// `token` gates the WebSocket upgrade: when `Some`, the client must present a
/// matching `?token=<value>` query parameter, otherwise the connection is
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
            let (mut writer, mut reader) = ws.split();
            // Subscribe this connection; the returned receiver drives its
            // outbound stream. Dropped connections are pruned by route_telemetry.
            let mut sub_rx = router.lock().subscribe_devtools();
            let mut host_rx = router.lock().subscribe_host_announce();
            // Replay the most recent telemetry batch so a freshly-connected
            // DevTools shows the current tree immediately (snapshot-on-connect,
            // FLUX-039), and the cached host identity so it learns which device
            // is streaming even when it subscribed after the host announced.
            let mut replay: Vec<Vec<u8>> = Vec::new();
            if let Some(announce) = router.lock().last_announce.clone() {
                replay.push(announce.to_bytes());
            }
            for event in router.lock().replay_last() {
                let frame = EnrichedTelemetryFrame {
                    version: flux_ir_serde::PROTOCOL_VERSION,
                    event_count: 1,
                    events: vec![event],
                };
                replay.push(frame.to_bytes());
            }
            // Outbound: enriched telemetry events AND host-identity frames share
            // a single sink (a SplitSink is not Clone, so we select! over both
            // receivers in one task that owns writer).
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
                            let Some(event) = event else { break };
                            let frame = EnrichedTelemetryFrame {
                                version: flux_ir_serde::PROTOCOL_VERSION,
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
            // Inbound: telemetry → enrich+broadcast; commands → host.
            // No request URL or body snippets are captured in telemetry (spec
            // §4.2 carries only IDs and spans); this path forwards raw events
            // to the router for enrichment, never persisting client request
            // metadata.
            // SECURITY (audit §6.1): DevTools clients may only send
            // `DebugCommand`s. The previous loop re-broadcast any inbound
            // `TelemetryFrame` to every other DevTools client as if the host
            // had emitted it — any client that could reach the (default
            // unauthenticated) DevTools port could inject fake VM steps, view
            // mutations and perf records into someone else's session.
            //
            // The trust model: telemetry flows host → server → DevTools;
            // commands flow DevTools → server → host. Reject anything that is
            // not a DebugCommand and never touch `route_telemetry` here.
            let router_in = router.clone();
            tokio::spawn(async move {
                while let Some(msg) = reader.next().await {
                    let Ok(msg) = msg else { continue };
                    let bytes = match &msg {
                        tokio_tungstenite::tungstenite::Message::Binary(b) => b,
                        _ => continue,
                    };
                    match flux_ir_serde::DebugCommandFrame::from_bytes(bytes) {
                        Some(frame) => {
                            // `DebugCommandFrame` wraps a `DebugCommand` plus
                            // an echo `command_id`. `route_command` takes the
                            // inner command; the id is a client-side receipt
                            // handle the host reconstructs when it replies.
                            if !router_in.lock().route_command(frame.command) {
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
        });
    }
}
