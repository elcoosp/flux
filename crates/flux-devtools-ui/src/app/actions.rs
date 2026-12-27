//! The DevTools keyboard/menu action vocabulary (roadmap §3) — one
//! `gpui::Action` struct per user gesture, bound in
//! [`root`](super::root) and dispatched from the keymap or the views'
//! context menus. (FLUX-088 split: the action types live apart from the
//! root view so the keymap surface is one reviewable unit.)

use flux_syntax::SignalId;
use gpui::Action;

use crate::state::PaneTarget;

/// Keyboard action: step the time-travel scrubber to the previous timeline
/// event. Bound to `cmd-[` (macOS) / `ctrl-[` (others).
#[derive(Clone, PartialEq, Action)]
#[action(namespace = flux_devtools, no_json)]
pub struct StepBack;

/// Keyboard action: step the time-travel scrubber to the next timeline event.
/// Bound to `cmd-]` (macOS) / `ctrl-]` (others).
#[derive(Clone, PartialEq, Action)]
#[action(namespace = flux_devtools, no_json)]
pub struct StepForward;

/// Keyboard action: jump the scrubber back to the live edge. Bound to `cmd-\`
/// (macOS) / `ctrl-\` (others).
#[derive(Clone, PartialEq, Action)]
#[action(namespace = flux_devtools, no_json)]
pub struct JumpToLive;

/// Keyboard action: focus the component-tree search box. Bound to `cmd-f`
/// (macOS) / `ctrl-f` (others).
#[derive(Clone, PartialEq, Action)]
#[action(namespace = flux_devtools, no_json)]
pub struct FocusSearch;

/// Menu action: inspect a signal node in the signal graph (revealing its reader
/// effects). Dispatched from the signal row right-click `ContextMenu`.
#[derive(Clone, PartialEq, Action)]
#[action(namespace = flux_devtools, no_json)]
pub struct InspectSignal {
    /// The signal id to select.
    pub id: SignalId,
}

/// Keyboard action: toggle a debugger pane's visibility. One variant per pane;
/// the [`PaneTarget`] payload selects which. Bound to `cmd-1..6`.
#[derive(Clone, PartialEq, Action)]
#[action(namespace = flux_devtools, no_json)]
pub struct TogglePane {
    /// Which pane to toggle.
    pub target: PaneTarget,
}
