//! Timeline + session-scoped accessors for
//! [`DevToolsState`](super::DevToolsState) (the FLUX-088 slice-15 split of the
//! former 1160-line `state.rs`): the view-frame push, the live snapshot, the
//! scrub reconstruction and the VM register view, all dispatched through the
//! effective host's session (FLUX-061/062).

use flux_syntax::Value;

use super::ingest::anonymous_session_host;
use super::session::DeviceSession;
use super::{DevToolsState, HostInfo, VmState};
use crate::time_travel::{ReconstructedState, ViewFrame};

impl DevToolsState {
    /// Appends a reconstructed view frame to the live component tree directly
    /// (used by tests and any caller that already holds a [`ViewFrame`]).
    pub fn push_view_frame(&self, frame: ViewFrame) {
        let key = self.effective_host_key();
        let mut sessions = self.sessions.write();
        let session = sessions
            .entry(key.clone())
            .or_insert_with(|| DeviceSession::new(anonymous_session_host(&key)));
        session.live.view_frames.push(frame);
    }

    /// A snapshot of the effective session's live reconstructed state. Views
    /// that need to read `view_frames` / `signal_edges` without holding a
    /// lock across their render use this instead of touching `sessions`
    /// directly.
    #[must_use]
    pub fn live_snapshot(&self) -> ReconstructedState {
        let key = self.effective_host_key();
        let sessions = self.sessions.read();
        sessions
            .get(&key)
            .map_or_else(ReconstructedState::base, |s| s.live.clone())
    }

    /// The current host identity, if known.
    #[must_use]
    pub fn host_info(&self) -> Option<HostInfo> {
        self.host.read().clone()
    }

    /// Reconstructs the full state at timeline `index` by replaying from the
    /// base snapshot to that point.
    ///
    /// Returns `None` if `index` is past the retained history.
    #[must_use]
    pub fn state_at(&self, index: usize) -> Option<ReconstructedState> {
        // Dispatch to the effective session; its `state_at` uses the
        // per-session checkpoints so a deep scrub replays only the tail.
        let key = self.effective_host_key();
        let sessions = self.sessions.read();
        sessions.get(&key).and_then(|s| s.state_at(index))
    }

    /// Number of retained timeline events.
    #[must_use]
    pub fn timeline_len(&self) -> usize {
        let key = self.effective_host_key();
        let sessions = self.sessions.read();
        sessions.get(&key).map_or(0, |s| s.timeline_len())
    }

    /// A view of the live VM state (cheap clone for rendering).
    #[must_use]
    pub fn vm_state(&self) -> VmState {
        // Dispatch to the effective session. The per-session state is the
        // single source of truth; `selected_host` (if set) or `active` picks
        // which session's register bank / IP / gas this returns.
        let key = self.effective_host_key();
        let sessions = self.sessions.read();
        match sessions.get(&key) {
            Some(s) => s.vm_state(),
            None => VmState {
                bytecode_offset: None,
                opcode: None,
                registers: Box::new(core::array::from_fn(|_| Value::Null)),
                gas_remaining: None,
                entry_gas: None,
                source_span: None,
            },
        }
    }
}
