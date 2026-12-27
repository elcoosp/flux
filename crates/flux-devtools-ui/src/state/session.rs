//! One host's reconstructed DevTools session for
//! [`DevToolsState`](super::DevToolsState) (the FLUX-088 slice-15 split of the
//! former 1160-line `state.rs`): its own live state plus its own retained
//! timeline and checkpoint table, so two simultaneous hosts can be scrubbed
//! independently (FLUX-061) and a deep scrub replays a bounded tail
//! (FLUX-062 time travel).

use flux_ir_serde::EnrichedTelemetryEvent;

use super::VmState;
use crate::time_travel::{ReconstructedState, TimelineBuffer, apply_event};

/// Number of events between reconstructed-state checkpoints. A scrub to any
/// index replays at most this many events from the nearest prior checkpoint,
/// so `state_at` is O(CHECKPOINT_INTERVAL) instead of O(index). 256 keeps the
/// checkpoint allocations bounded (~1 checkpoint per 256 events) while making
/// the worst-case replay ~5-10 ms even for large states.
pub(crate) const CHECKPOINT_INTERVAL: u64 = 256;

/// One host's reconstructed DevTools session: its own live state plus its own
/// retained timeline (so two simultaneous hosts can be scrubbed independently).
#[derive(Clone, Debug)]
pub struct DeviceSession {
    /// The host identity this session belongs to.
    pub host: super::HostInfo,
    /// Reconstructed state at the live (newest) timeline index.
    pub live: ReconstructedState,
    /// Retained telemetry history for this host (ADR-0042).
    pub timeline: TimelineBuffer,
    /// Monotonic count of every event this session ingested, including
    /// evicted ones. Used to map a relative timeline index to the absolute
    /// index the checkpoint table is keyed on.
    pub total_events: u64,
    /// Periodic snapshots of `live`, keyed by the absolute event index they
    /// were taken after. Bounds `state_at`'s replay to ≤ `CHECKPOINT_INTERVAL`.
    pub checkpoints: std::collections::VecDeque<(u64, ReconstructedState)>,
}

impl DeviceSession {
    /// Creates an empty session for `host`.
    #[must_use]
    pub fn new(host: super::HostInfo) -> Self {
        Self {
            host,
            live: ReconstructedState::base(),
            timeline: TimelineBuffer::new(crate::time_travel::DEFAULT_CAPACITY),
            total_events: 0,
            checkpoints: std::collections::VecDeque::new(),
        }
    }

    /// Ingests one enriched telemetry event into this session.
    ///
    /// Audit fix (perf): `reconstruct_state(&self.live, &[event])` cloned the
    /// entire `ReconstructedState` on every event — O(n) allocations per
    /// event, per session, on the ingest path. `apply_event` mutates in place,
    /// so an event costs O(fields it touches) instead of O(whole state).
    pub fn handle_telemetry(&mut self, event: &EnrichedTelemetryEvent) {
        apply_event(&mut self.live, event);
        self.timeline.push(event.clone());
        self.total_events += 1;
        if self.total_events % CHECKPOINT_INTERVAL == 0 {
            self.checkpoints
                .push_back((self.total_events - 1, self.live.clone()));
            let min_abs = self.total_events.saturating_sub(self.timeline.len() as u64);
            while let Some(&(abs, _)) = self.checkpoints.front() {
                if abs < min_abs {
                    self.checkpoints.pop_front();
                } else {
                    break;
                }
            }
        }
    }

    /// Reconstructs this session's state at timeline `index` via the latest
    /// checkpoint at or before it plus a bounded replay (≤ CHECKPOINT_INTERVAL).
    #[must_use]
    pub fn state_at(&self, index: usize) -> Option<ReconstructedState> {
        let tl_len = self.timeline.len();
        if index >= tl_len {
            return None;
        }
        let front_abs = self.total_events.saturating_sub(tl_len as u64);
        let target_abs = front_abs + index as u64;

        let (start_abs, mut state) = self
            .checkpoints
            .iter()
            .rev()
            .find(|(abs, _)| *abs <= target_abs)
            .map(|(abs, s)| (*abs + 1, s.clone()))
            .unwrap_or_else(|| (front_abs, ReconstructedState::base()));

        let start_rel = (start_abs.saturating_sub(front_abs)) as usize;
        for i in start_rel..=index {
            let event = self.timeline.snapshot_at(i)?;
            apply_event(&mut state, event);
        }
        Some(state)
    }

    /// Number of retained timeline events for this host.
    #[must_use]
    pub fn timeline_len(&self) -> usize {
        self.timeline.len()
    }

    /// A view of this session's live VM state (cheap clone for rendering).
    #[must_use]
    pub fn vm_state(&self) -> VmState {
        VmState {
            bytecode_offset: self.live.bytecode_offset,
            opcode: self.live.opcode,
            registers: self.live.registers.clone(),
            gas_remaining: self.live.gas_remaining,
            // The wire telemetry does not currently carry the entry budget;
            // the gauge degrades to a raw count when this is `None`.
            entry_gas: None,
            source_span: None,
        }
    }
}
