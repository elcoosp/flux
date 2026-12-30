//! Telemetry ingest for [`DevToolsState`](super::DevToolsState) (the FLUX-088
//! slice-15 split of the former 1160-line `state.rs`): the single
//! `handle_telemetry` entry point the wire client routes every event through,
//! plus the FLUX-059 render-perf record store the flamegraph renders.

use flux_ir_serde::EnrichedTelemetryEvent;
use flux_perf_harness::MetricRecord;

use super::{DevToolsState, DeviceSession, HostInfo, HostKey};

impl DevToolsState {
    /// Ingests one enriched telemetry event into the active host session.
    ///
    /// Legacy (untagged) ingest path: events route to whatever host announced
    /// most recently. Tagged frames (ADR-0062) route per connection via
    /// [`DevToolsState::handle_telemetry_for`] instead.
    pub fn handle_telemetry(&self, event: EnrichedTelemetryEvent) {
        let key = self.active_host_key();
        self.route_event_to_session(&key, event);
    }

    /// Ingests one enriched telemetry event into the session of the
    /// server-tagged connection `host_id` (ADR-0062, FLUX-061) — the row's
    /// "keyed by the `EnrichedTelemetryEvent` source" routing. An id the
    /// client has no announce for yet still gets its own session, keyed by
    /// the id alone, until the tagged announce resolves the identity.
    pub fn handle_telemetry_for(&self, host_id: u32, event: EnrichedTelemetryEvent) {
        let key = self
            .host_ids
            .read()
            .get(&host_id)
            .cloned()
            .unwrap_or_else(|| HostKey::unknown_connection(host_id));
        self.route_event_to_session(&key, event);
    }

    /// Routes one event into the session `key` (creating it on first sight)
    /// and feeds the network/perf inspectors. The routing core shared by the
    /// legacy active-key path and the ADR-0062 tagged path.
    fn route_event_to_session(&self, key: &HostKey, event: EnrichedTelemetryEvent) {
        let evicted = {
            let mut sessions = self.sessions.write();
            let session = sessions
                .entry(key.clone())
                .or_insert_with(|| DeviceSession::new(anonymous_session_host(key)));
            let cap = session.timeline.capacity();
            let before = session.timeline.len();
            session.handle_telemetry(&event);
            let after = session.timeline.len();
            // Ring eviction iff we were saturated and the length did not grow.
            before == cap && after == cap
        };
        if evicted {
            let mut scrub = self.scrub_index.write();
            *scrub = scrub.map(|i| i.saturating_sub(1));
        }
        self.feed_inspectors(&event);
    }

    /// Feeds the network inspector (FLUX-060) and the perf-record store from
    /// the HTTP capability telemetry. Shared by every ingest path: the
    /// inspectors predate per-host sessions and render one merged view.
    fn feed_inspectors(&self, event: &EnrichedTelemetryEvent) {
        match event {
            EnrichedTelemetryEvent::NetworkRequest {
                request_id,
                method,
                url,
                body,
                capability_id,
                ..
            } => self.ingest_network_request(
                *request_id,
                method.clone(),
                url.clone(),
                body.clone(),
                *capability_id,
            ),
            EnrichedTelemetryEvent::NetworkResponse {
                request_id,
                status_code,
                latency_ms,
                body,
                result_kind,
                ..
            } => self.ingest_network_response(
                *request_id,
                *status_code,
                *latency_ms,
                body.clone(),
                *result_kind,
            ),
            EnrichedTelemetryEvent::PerfRecord { json } => {
                self.ingest_perf_record(json);
            }
            _ => {}
        }
    }

    /// Ingests a render-perf harness [`MetricRecord`] (PRD-J / FLUX-059) emitted
    /// as a `PerfRecord` telemetry event. Records whose JSON fails to parse are
    /// dropped with a warning rather than crashing the client (AGENTS.md: never
    /// panic in prod). Returns `true` if the record was accepted.
    pub fn ingest_perf_record(&self, json: &str) -> bool {
        match MetricRecord::from_json(json) {
            Ok(record) => {
                let mut records = self.perf_records.write();
                // Bound the retained records like the timeline buffer so a
                // long-running session cannot grow without limit.
                const MAX_PERF_RECORDS: usize = 1024;
                if records.len() >= MAX_PERF_RECORDS {
                    records.remove(0);
                }
                records.push(record);
                drop(records);
                *self.perf_record_generation.write() += 1;
                true
            }
            Err(e) => {
                tracing::warn!(%e, "dropping unparseable PerfRecord JSON");
                false
            }
        }
    }

    /// A snapshot of the retained render-perf [`MetricRecord`]s in arrival order
    /// (FLUX-059). Empty until a `PerfRecord` telemetry event arrives.
    #[must_use]
    pub fn perf_records(&self) -> Vec<MetricRecord> {
        self.perf_records.read().clone()
    }

    /// Number of retained render-perf [`MetricRecord`]s (FLUX-059).
    #[must_use]
    pub fn perf_record_count(&self) -> usize {
        self.perf_records.read().len()
    }

    /// Monotonic generation counter for the retained perf-record buffer.
    /// View-layer caches compare this against their last-seen value to
    /// decide whether to recompute; a length-based check would miss the
    /// "evict-oldest-and-push-new" case once the buffer is at capacity.
    #[must_use]
    pub fn perf_record_generation(&self) -> u64 {
        *self.perf_record_generation.read()
    }
}

/// Builds the synthetic [`HostInfo`] an implicitly-created session carries when
/// telemetry arrives for a [`HostKey`] that never announced (legacy single-host
/// mode): the key's identity with no capability list.
pub(crate) fn anonymous_session_host(key: &HostKey) -> HostInfo {
    HostInfo {
        platform: key.platform.clone(),
        device: key.device.clone(),
        capabilities: Vec::new(),
    }
}
