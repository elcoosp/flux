//! The signal-graph abstraction a handler reads from and writes to, plus the
//! in-memory store used by tests and the dev server. Split out of the former
//! monolithic `vm.rs` (FLUX-088); behavior is unchanged.

use std::collections::{HashMap, HashSet};

use flux_syntax::{SignalId, Value};

use super::state::CellState;

/// The signal graph a handler reads from and writes to.
pub trait SignalStore {
    /// Returns the current value of `id`, or `None` if unbound.
    fn read(&self, id: SignalId) -> Option<Value>;
    /// Writes `value` into `id`, resolving any pending/error cell back to `Ready`.
    fn write(&mut self, id: SignalId, value: Value);
    /// Returns every written signal as a sorted `(id, value)` list.
    ///
    /// Used by [`crate::vm::run`] to populate [`super::state::VmOutcome::signals`];
    /// the oracle needs a total snapshot, not a diff, so the production runtimes
    /// can compare final state against the golden vectors.
    fn snapshot(&self) -> Vec<(SignalId, Value)>;
    /// Allocates a fresh, unbound signal id for a new capability result cell.
    fn allocate_cell(&mut self) -> SignalId;
    /// Returns the reactive [`CellState`] of `id`, defaulting to `Ready(Null)`
    /// for unbound cells (an `AWAIT` only parks on `Pending`).
    fn cell_state(&self, id: SignalId) -> CellState;
    /// Marks `id` as `Pending` (an async capability has started).
    fn mark_pending(&mut self, id: SignalId);
    /// Resolves `id` with `value`, flipping it back to `Ready(value)`.
    fn resolve_cell(&mut self, id: SignalId, value: Value);
}

/// In-memory [`SignalStore`] used by tests and the dev server.
#[derive(Clone, Debug)]
pub struct InMemorySignals {
    values: HashMap<SignalId, Value>,
    states: HashMap<SignalId, CellState>,
    next_cell: SignalId,
    /// Audit fix: the set of signal ids explicitly `write`-ten since the store
    /// was created. `snapshot()` returns only these, so a conformance harness
    /// that seeds cells via `from_signals(seeds)` no longer sees those seeds
    /// echoed into `VmOutcome::signals` — the previous behavior made "the
    /// handler wrote nothing" indistinguishable from "the handler rewrote
    /// everything".
    written: HashSet<SignalId>,
}

impl Default for InMemorySignals {
    fn default() -> Self {
        Self {
            values: HashMap::new(),
            states: HashMap::new(),
            // Fresh result cells start well above the low, fixed ids that golden
            // vectors and handlers use (e.g. 99), so `allocate_cell` never collides.
            next_cell: 1_000_000,
            written: HashSet::new(),
        }
    }
}

impl SignalStore for InMemorySignals {
    fn read(&self, id: SignalId) -> Option<Value> {
        self.values.get(&id).cloned()
    }
    fn write(&mut self, id: SignalId, value: Value) {
        self.values.insert(id, value.clone());
        self.states.insert(id, CellState::Ready(value));
        // Audit fix: record explicit writes so `snapshot` can filter out
        // pre-seeded cells.
        self.written.insert(id);
    }
    fn snapshot(&self) -> Vec<(SignalId, Value)> {
        // Audit fix: only report signals that were actually written during
        // this run. Pre-seeded cells from `from_signals(seeds)` are not
        // written, so they no longer pollute `VmOutcome::signals` with
        // values the handler never touched.
        let mut out: Vec<(SignalId, Value)> = self
            .values
            .iter()
            .filter(|(k, _)| self.written.contains(k))
            .map(|(k, v)| (*k, v.clone()))
            .collect();
        out.sort_by_key(|(k, _)| *k);
        out
    }
    fn allocate_cell(&mut self) -> SignalId {
        // Skip ids already used by the program (golden vectors use low, fixed ids
        // like 99) by drawing from a high ceiling reserved for runtime allocation.
        self.next_cell += 1;
        self.next_cell
    }
    fn cell_state(&self, id: SignalId) -> CellState {
        if let Some(state) = self.states.get(&id) {
            return state.clone();
        }
        match self.values.get(&id) {
            Some(v) => CellState::Ready(v.clone()),
            None => CellState::Ready(Value::Null),
        }
    }
    fn mark_pending(&mut self, id: SignalId) {
        self.states.insert(id, CellState::Pending);
    }
    fn resolve_cell(&mut self, id: SignalId, value: Value) {
        self.values.insert(id, value.clone());
        self.states.insert(id, CellState::Ready(value));
    }
}

impl InMemorySignals {
    /// Builds a store from an iterator of `(id, value)` pairs.
    #[must_use]
    pub fn from_signals(signals: impl IntoIterator<Item = (SignalId, Value)>) -> Self {
        let values: HashMap<SignalId, Value> = signals.into_iter().collect();
        let states = values
            .iter()
            .map(|(k, v)| (*k, CellState::Ready(v.clone())))
            .collect();
        Self {
            written: HashSet::new(),
            values,
            states,
            next_cell: 1_000_000,
        }
    }
}
