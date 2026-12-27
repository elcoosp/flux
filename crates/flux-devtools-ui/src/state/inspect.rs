//! The FLUX-060 inspectors for [`DevToolsState`](super::DevToolsState) (the
//! FLUX-088 slice-15 split of the former 1160-line `state.rs`): the retained
//! structured-log stream and the HTTP-exchange network log, each with a single
//! ingest point and a bounded buffer.

use super::DevToolsState;
use crate::time_travel::{LogEntry, LogLevel, NetworkRecord};

impl DevToolsState {
    /// Appends a structured log record to the retained log buffer (FLUX-060).
    ///
    /// The dev server already emits `tracing` output (AGENTS.md §3.12); a
    /// subscriber forwards records here. This is the single ingest point so the
    /// log viewer reads a consistent, bounded buffer.
    pub fn ingest_log(&self, entry: LogEntry) {
        self.logs.write().push(entry);
    }

    /// A snapshot of the retained log records (oldest first).
    #[must_use]
    pub fn log_snapshot(&self) -> Vec<LogEntry> {
        self.logs.read().snapshot()
    }

    /// The active log-level filter, or `None` if all levels are shown.
    #[must_use]
    pub fn log_level_filter(&self) -> Option<LogLevel> {
        *self.log_level_filter.read()
    }

    /// Sets the minimum log level to display (`None` shows every level).
    pub fn set_log_level_filter(&self, level: Option<LogLevel>) {
        *self.log_level_filter.write() = level;
    }

    /// The log snapshot after applying the active level filter.
    #[must_use]
    pub fn filtered_log_snapshot(&self) -> Vec<LogEntry> {
        let filter = *self.log_level_filter.read();
        match filter {
            None => self.log_snapshot(),
            Some(min) => self
                .log_snapshot()
                .into_iter()
                .filter(|e| e.level >= min)
                .collect(),
        }
    }

    /// Empties the retained log buffer (used by the "Clear logs" dialog).
    pub fn clear_logs(&self) {
        self.logs.write().clear();
    }

    /// Records an outbound HTTP request into the network inspector log (FLUX-060).
    ///
    /// The host emits `TelemetryEvent::NetworkRequest` when the `Http` capability
    /// (FLUX-047) issues a fetch; this starts the exchange `Pending`. This is the
    /// single ingest point so the network inspector reads a consistent, bounded
    /// buffer.
    pub fn ingest_network_request(
        &self,
        request_id: u32,
        method: String,
        url: String,
        body: Option<String>,
        capability_id: u32,
    ) {
        self.net.write().push_request(NetworkRecord::from_request(
            request_id,
            method,
            url,
            body,
            capability_id,
        ));
    }

    /// Records a resolved HTTP response into the network inspector log (FLUX-060),
    /// pairing it with the pending request by `request_id`.
    ///
    /// A response whose request was never retained (evicted or never seen) is
    /// dropped silently — the inspector only shows complete exchanges it can
    /// attribute to a request.
    pub fn ingest_network_response(
        &self,
        request_id: u32,
        status_code: u16,
        latency_ms: u32,
        body: Option<String>,
        result_kind: u8,
    ) {
        self.net
            .write()
            .push_response(request_id, status_code, latency_ms, body, result_kind);
    }

    /// A snapshot of the retained HTTP exchanges (oldest first).
    #[must_use]
    pub fn network_snapshot(&self) -> Vec<NetworkRecord> {
        self.net.read().snapshot()
    }
}
