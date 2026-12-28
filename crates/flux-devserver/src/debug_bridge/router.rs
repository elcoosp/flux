//! The DevTools bridge routing core: the [`DevToolsRouter`] fan-out state.
//!
//! Split out of the former monolithic `router.rs` (FLUX-088): this module is
//! the pure routing core — telemetry from the host is enriched and broadcast
//! to every subscribed DevTools client, commands are forwarded to the host —
//! and holds no network state, so it is unit-tested directly. The WebSocket
//! accept loop that feeds it lives in [`super::serve`] (the only I/O path in
//! the bridge).

use flux_ir_serde::{DebugCommand, EnrichedTelemetryEvent, HostAnnounceFrame, TelemetryEvent};
use tokio::sync::mpsc;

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

    /// The most recent host-identity frame, if the host already announced —
    /// replayed by the accept loop to DevTools clients that subscribe after
    /// the announcement so they learn which device is streaming.
    #[must_use]
    pub fn last_announce(&self) -> Option<&HostAnnounceFrame> {
        self.last_announce.as_ref()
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
