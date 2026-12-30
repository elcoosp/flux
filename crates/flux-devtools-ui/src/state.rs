//! Central DevTools state (spec §5.2), decoupled from gpui so it is unit
//! testable. The gpui views read from this through a `parking_lot::RwLock`.
//!
//! # Module layout (FLUX-088 slice 15, split of the former 1160-line `state.rs`)
//!
//! This file is the state façade — the [`VmState`] snapshot vocabulary, the
//! [`DevToolsState`] struct itself, its constructor and the scrub/signal-pane
//! accessors — and the per-responsibility modules keep the split invisible to
//! every consumer (each item is re-exported here, so `crate::state::X` paths
//! are unchanged):
//!
//! - [`host`] — host identity ([`HostInfo`] / [`HostKey`]), the multi-device
//!   session map management (FLUX-061) and the `MAX_SESSIONS` eviction cap.
//! - [`session`] — one host's [`DeviceSession`]: live state, retained timeline,
//!   checkpointed scrubs (FLUX-062 time travel).
//! - [`pane`] — the [`PaneTarget`] / [`PaneTargetSet`] visibility vocabulary.
//! - [`ingest`] — the telemetry ingest path (FLUX-061 routing, FLUX-059 perf
//!   records).
//! - [`inspect`] — the FLUX-060 structured-log and network inspectors.
//! - [`timeline`] — session-scoped view-frame / timeline / VM-state accessors.
//! - [`tests`] — the state machine's unit tests.

use parking_lot::RwLock;
use std::collections::BTreeMap;

use flux_perf_harness::MetricRecord;
use flux_syntax::SignalId;

use crate::time_travel::{LogBuffer, LogLevel, NetworkLog};

mod host;
mod ingest;
mod inspect;
mod pane;
mod session;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_sessions;
mod timeline;

pub use host::{HostInfo, HostKey};
pub use pane::{PaneTarget, PaneTargetSet};
pub use session::DeviceSession;

/// Snapshot of the VM register/instruction view.
#[derive(Clone, Debug, PartialEq)]
pub struct VmState {
    /// VM instruction pointer (bytecode offset).
    pub bytecode_offset: Option<u32>,
    /// Opcode at the instruction pointer.
    pub opcode: Option<u8>,
    /// Register bank r0–r15.
    pub registers: Box<[flux_syntax::Value; 16]>,
    /// Remaining gas.
    pub gas_remaining: Option<u32>,
    /// The handler's entry-gas budget, when the wire carries it. The DevTools
    /// gauge uses this to show "remaining / budget" as a percentage rather
    /// than against a hard-coded UI-side constant (which drifted silently
    /// when the VM's budget changed). `None` when the telemetry event does
    /// not include the budget — the pane renders the raw count without a
    /// percentage in that case.
    pub entry_gas: Option<u32>,
    /// `.flux` source span of the current instruction, if resolvable.
    pub source_span: Option<flux_syntax::Span>,
}

/// DevTools' shared state: the retained timeline, the legacy single-host
/// mirror, per-host sessions, and the new checkpoints used to bound
/// `state_at` replays.
#[derive(Debug)]
pub struct DevToolsState {
    /// Retained structured log stream for the log viewer (FLUX-060). Bounded; the
    /// oldest record is evicted once at capacity, mirroring the timeline buffer.
    pub logs: RwLock<LogBuffer>,
    /// Retained HTTP exchange log for the network inspector (FLUX-060). Bounded;
    /// the oldest exchange is evicted once at capacity. Fed from the host's
    /// `TelemetryEvent::NetworkRequest` / `NetworkResponse` telemetry.
    pub net: RwLock<NetworkLog>,
    /// The host currently streaming telemetry, if any. `None` until the first
    /// `HostAnnounce` arrives (the dev server sends one per host connection).
    pub host: RwLock<Option<HostInfo>>,
    /// Per-host reconstructed sessions, keyed by [`HostKey`] (FLUX-061). Lets
    /// DevTools connect to more than one host at once and scrub each independently.
    pub sessions: RwLock<BTreeMap<HostKey, DeviceSession>>,
    /// Arrival order of `sessions` keys (most-recent last). Bounds the map:
    /// every `HostAnnounce` calls `set_host`, which would otherwise grow
    /// `sessions` without limit if a client cycled through many distinct
    /// host identities. When the cap is exceeded the oldest non-active
    /// session is evicted (see [`host::MAX_SESSIONS`]).
    pub session_order: RwLock<std::collections::VecDeque<HostKey>>,
    /// Server-assigned connection id → session key (ADR-0062, FLUX-061).
    /// Tagged telemetry routes through this map, so events land in the
    /// session of the connection that emitted them instead of whichever
    /// host announced most recently.
    pub host_ids: RwLock<std::collections::BTreeMap<u32, HostKey>>,
    /// The host whose telemetry the `handle_telemetry` ingest path
    /// (`state::ingest`) currently routes to (the most recent `HostAnnounce` on
    /// this connection). `None` until a host announces, then the anonymous key.
    pub active: RwLock<Option<HostKey>>,
    /// Render-perf harness [`MetricRecord`]s (PRD-J / FLUX-059) ingested from
    /// `PerfRecord` telemetry events, in arrival order. This is the backing
    /// store the timeline/flamegraph view renders. Bounded like the timeline.
    pub perf_records: RwLock<Vec<MetricRecord>>,
    /// Monotonic counter incremented on every successful `ingest_perf_record`.
    /// Used by view-layer caches (the TimelineView flamegraph rows) to skip
    /// recomputation of unchanged data. `perf_records.len()` alone cannot
    /// serve this purpose: once the bounded buffer saturates, further pushes
    /// evict from the front and push to the back, keeping the length constant.
    pub perf_record_generation: RwLock<u64>,

    /// The host the UI is inspecting. `None` falls back to `active` (the
    /// most-recently-announced host). Set via [`HostKey`]-keyed selection; every
    /// session-scoped accessor (`vm_state` / `state_at` / `timeline_len` /
    /// `push_view_frame` / `live_snapshot`) dispatches through the effective
    /// host key.
    pub selected_host: RwLock<Option<HostKey>>,
    /// The timeline index the user is currently scrubbing to via the time-travel
    /// slider (`None` = live edge). Shared so other panes can reflect the
    /// scrubbed state (FLUX-062 time-travel UX).
    pub scrub_index: RwLock<Option<usize>>,
    /// The signal node currently selected in the signal graph (None = none).
    /// Selecting reveals the effect ids that re-run when the signal changes.
    pub selected_signal: RwLock<Option<SignalId>>,
    /// Per-pane visibility toggled by keyboard shortcuts (roadmap §3). A hidden
    /// pane is removed from the resizable layout so its column/row space is
    /// reclaimed by the remaining panes. Defaults to all-visible.
    pub pane_hidden: RwLock<PaneTargetSet>,
    /// Optional minimum level for the log viewer (roadmap §5 quick win: a
    /// `Popover` lets the user hide noisier levels). `None` shows everything.
    pub log_level_filter: RwLock<Option<LogLevel>>,
}

impl DevToolsState {
    /// Creates an empty state with the default timeline capacity.
    #[must_use]
    pub fn new() -> Self {
        Self {
            logs: RwLock::new(LogBuffer::new(512)),
            net: RwLock::new(NetworkLog::new(512)),
            host: RwLock::new(None),
            sessions: RwLock::new(BTreeMap::new()),
            session_order: RwLock::new(std::collections::VecDeque::new()),
            host_ids: RwLock::new(std::collections::BTreeMap::new()),
            active: RwLock::new(None),
            perf_records: RwLock::new(Vec::new()),
            perf_record_generation: RwLock::new(0),
            selected_host: RwLock::new(None),
            scrub_index: RwLock::new(None),
            selected_signal: RwLock::new(None),
            pane_hidden: RwLock::new(PaneTargetSet::all_visible()),
            log_level_filter: RwLock::new(None),
        }
    }

    /// The timeline index the time-travel slider is currently scrubbed to, or
    /// `None` when following the live edge.
    #[must_use]
    pub fn scrub_index(&self) -> Option<usize> {
        *self.scrub_index.read()
    }

    /// The signal node currently selected in the signal graph (`None` = none).
    #[must_use]
    pub fn selected_signal(&self) -> Option<SignalId> {
        *self.selected_signal.read()
    }

    /// Selects a signal node (revealing its reader effects), replacing any prior
    /// selection. Used by the context-menu "Inspect" action and row clicks.
    pub fn set_selected_signal(&self, id: SignalId) {
        *self.selected_signal.write() = Some(id);
    }

    /// Sets the time-travel scrub index (`None` returns to the live edge) and
    /// notifies so every pane repaints to the scrubbed state.
    pub fn set_scrub_index(&self, index: Option<usize>) {
        *self.scrub_index.write() = index;
    }

    /// Toggles the selected signal node in the signal graph. Clicking a signal
    /// selects it (revealing its reader effects); clicking it again deselects.
    /// Selecting a different signal switches the selection.
    pub fn toggle_signal_selection(&self, id: SignalId) {
        let mut selected = self.selected_signal.write();
        if *selected == Some(id) {
            *selected = None;
        } else {
            *selected = Some(id);
        }
    }
}

impl Default for DevToolsState {
    fn default() -> Self {
        Self::new()
    }
}
