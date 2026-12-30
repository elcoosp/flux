//! The DevTools bridge routing core: the [`DevToolsRouter`] fan-out state.
//!
//! Split out of the former monolithic `router.rs` (FLUX-088): this module is
//! the pure routing core — telemetry from the host is enriched and broadcast
//! to every subscribed DevTools client, commands are forwarded to the host —
//! and holds no network state, so it is unit-tested directly. The WebSocket
//! accept loop that feeds it lives in [`super::serve`] (the only I/O path in
//! the bridge).

use std::collections::BTreeMap;

use flux_ir_serde::{
    DebugCommandFrame, EnrichedTelemetryEvent, TaggedHostAnnounceFrame, TelemetryEvent,
    UNTAGGED_HOST_ID,
};
use tokio::sync::mpsc;

use crate::debug_bridge::{SourceMap, enrich};

/// Upper bound on the announce-replay map. Mirrors the client's
/// `MAX_SESSIONS`: a server cannot realistically host more simultaneously
/// announceable devices than this, and replaying more identities to a
/// freshly-connected DevTools client would not render usefully.
const MAX_ANNOUNCES: usize = 16;

/// `DevToolsRouter` is the pure routing core: telemetry from the host is
/// enriched, tagged with the originating host connection's server-assigned
/// id (ADR-0062 / FLUX-061), and broadcast to every subscribed DevTools
/// client; commands from a DevTools client are forwarded to the host. It
/// holds no network state, so it is unit-tested directly. A separate channel
/// carries [`TaggedHostAnnounceFrame`]s so the DevTools UI learns which
/// devices are streaming (the server learns this from each host `Hello` and
/// re-broadcasts it to every connected DevTools client).
#[derive(Debug)]
pub struct DevToolsRouter {
    source_map: SourceMap,
    /// One sender per connected DevTools client (tagged telemetry stream).
    devtools: Vec<mpsc::Sender<(u32, EnrichedTelemetryEvent)>>,
    /// One sender per connected DevTools client (host-identity stream).
    host_announce: Vec<mpsc::Sender<TaggedHostAnnounceFrame>>,
    /// Where host-bound `DebugCommand`s are forwarded. The whole
    /// [`DebugCommandFrame`] travels (not just the inner command) so the echo
    /// `command_id` a DevTools client minted reaches the host intact (FLUX-062).
    host_command: mpsc::Sender<DebugCommandFrame>,
    /// The most recent enriched telemetry batch, replayed to DevTools clients
    /// that subscribe after it was emitted (snapshot-on-connect, FLUX-039),
    /// each event paired with its originating host id (ADR-0062).
    last_enriched: Vec<(u32, EnrichedTelemetryEvent)>,
    /// Every current host identity keyed by its server-assigned id, replayed
    /// to DevTools clients that subscribe after the announces (the common
    /// case: hosts connect at app boot, DevTools launches later) so they
    /// learn which devices are streaming instead of showing "awaiting
    /// host…" forever (ADR-0062: per-id, not a single slot).
    announces: BTreeMap<u32, TaggedHostAnnounceFrame>,
}

impl DevToolsRouter {
    /// Creates a router; `host_command` receives every forwarded
    /// [`DebugCommandFrame`].
    #[must_use]
    pub fn new(source_map: SourceMap, host_command: mpsc::Sender<DebugCommandFrame>) -> Self {
        Self {
            source_map,
            devtools: Vec::new(),
            host_announce: Vec::new(),
            host_command,
            last_enriched: Vec::new(),
            announces: BTreeMap::new(),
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
    /// subscribed DevTools client (snapshot-on-connect, FLUX-039), each event
    /// paired with its originating host id (ADR-0062).
    #[must_use]
    pub fn replay_last(&self) -> Vec<(u32, EnrichedTelemetryEvent)> {
        self.last_enriched.clone()
    }

    /// Every cached host identity in id order, replayed by the accept loop to
    /// DevTools clients that subscribe after the announcements (ADR-0062).
    #[must_use]
    pub fn replay_announces(&self) -> Vec<TaggedHostAnnounceFrame> {
        self.announces.values().cloned().collect()
    }

    /// Registers a new DevTools client and returns its event receiver.
    pub fn subscribe_devtools(&mut self) -> mpsc::Receiver<(u32, EnrichedTelemetryEvent)> {
        let (tx, rx) = mpsc::channel(1024);
        self.devtools.push(tx);
        rx
    }

    /// Registers a new DevTools client for the host-identity stream and returns
    /// its receiver.
    pub fn subscribe_host_announce(&mut self) -> mpsc::Receiver<TaggedHostAnnounceFrame> {
        let (tx, rx) = mpsc::channel(1024);
        self.host_announce.push(tx);
        rx
    }

    /// Broadcasts a tagged host-identity frame to all subscribed DevTools
    /// clients and caches it (per id) for later subscribers. Returns the
    /// number of clients reached.
    pub fn announce_host(&mut self, announce: &TaggedHostAnnounceFrame) -> usize {
        // Cache it so a DevTools client that subscribes later (after the host
        // already announced) still learns the device identity on connect. The
        // map is keyed by the server-assigned id, so simultaneous hosts never
        // overwrite each other's identity (ADR-0062).
        self.announces.insert(announce.host_id, announce.clone());
        while self.announces.len() > MAX_ANNOUNCES {
            // Ids grow monotonically, so the smallest id is the oldest
            // connection; its replay entry is best-effort anyway.
            let Some(oldest) = self.announces.keys().next().copied() else {
                break;
            };
            self.announces.remove(&oldest);
        }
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
        tracing::debug!(
            reached,
            id = announce.host_id,
            "announce_host: broadcast complete"
        );
        reached
    }

    /// Enriches a host telemetry event, tags it with the originating host's
    /// server-assigned id (`None` → [`UNTAGGED_HOST_ID`]), and broadcasts it
    /// to all DevTools clients. Returns the number of clients reached.
    pub fn route_telemetry(&mut self, event: &TelemetryEvent, host: Option<u32>) -> usize {
        let enriched = enrich(event, &self.source_map);
        let host_id = host.unwrap_or(UNTAGGED_HOST_ID);
        // Cache the last enriched batch so a freshly-connected DevTools client
        // can replay the current tree without waiting for the next mutation.
        self.last_enriched.push((host_id, enriched.clone()));
        if self.last_enriched.len() > 1024 {
            self.last_enriched.drain(0..self.last_enriched.len() - 1024);
        }
        let mut reached = 0;
        self.devtools
            .retain(|tx| match tx.try_send((host_id, enriched.clone())) {
                Ok(()) => {
                    reached += 1;
                    true
                }
                // Disconnected or lagged (Full): evict the slow client.
                Err(_) => false,
            });
        tracing::debug!(
            reached,
            host = host_id,
            "route_telemetry: broadcast complete"
        );
        reached
    }

    /// Forwards a `DebugCommandFrame` (command + echo `command_id`) to the host
    /// relay. Returns `false` if the relay channel is gone or full.
    #[must_use]
    pub fn route_command(&self, frame: DebugCommandFrame) -> bool {
        self.host_command.try_send(frame).is_ok()
    }
}
