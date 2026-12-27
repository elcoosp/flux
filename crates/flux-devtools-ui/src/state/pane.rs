//! Pane visibility for [`DevToolsState`](super::DevToolsState) (the FLUX-088
//! slice-15 split of the former 1160-line `state.rs`): the six-pane
//! keyboard-driven visibility vocabulary (roadmap §3) and its toggles.

use super::DevToolsState;

/// Identifies one of the six debugger panes, for keyboard-driven visibility
/// toggles and focus targeting.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PaneTarget {
    /// VM Inspector pane.
    Vm,
    /// Signals pane.
    Signals,
    /// Timeline pane.
    Timeline,
    /// Component Tree pane.
    Tree,
    /// Logs pane.
    Logs,
    /// Network pane.
    Network,
}

/// A compact set of [`PaneTarget`]s (one bit per pane) stored behind a lock so
/// keyboard handlers can flip visibility without per-field locks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PaneTargetSet {
    /// Bitmask of hidden panes (`1 << target as u8`).
    hidden: u8,
}

impl PaneTargetSet {
    /// All six panes visible.
    #[must_use]
    pub fn all_visible() -> Self {
        Self { hidden: 0 }
    }

    /// Flips the visibility of `target`; returns the new visibility.
    pub fn toggle(&mut self, target: PaneTarget) -> bool {
        self.hidden ^= 1 << (target as u8);
        self.is_visible(target)
    }

    /// `true` when `target` is currently visible.
    #[must_use]
    pub fn is_visible(&self, target: PaneTarget) -> bool {
        (self.hidden & (1 << (target as u8))) == 0
    }
}

impl DevToolsState {
    /// `true` when the given pane is currently visible.
    #[must_use]
    pub fn is_pane_visible(&self, target: PaneTarget) -> bool {
        self.pane_hidden.read().is_visible(target)
    }

    /// Flips the visibility of `target` and returns whether it is now visible.
    /// Panes hidden this way are dropped from the resizable layout so their
    /// space is reclaimed by the remaining panes.
    pub fn toggle_pane(&self, target: PaneTarget) -> bool {
        self.pane_hidden.write().toggle(target)
    }
}
