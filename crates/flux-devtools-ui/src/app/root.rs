//! The root DevTools window view — [`DevToolsRoot`] owns the shared
//! [`DevToolsState`], creates the six debugger panes once, and wires the
//! keyboard shortcuts (`cmd-[`/`]`/`\`, `cmd-f`, `cmd-1..6`) plus the
//! signal-inspect menu action. (FLUX-088 split: the root's state and handlers
//! live apart from the [`Render`](gpui::Render) layout, which is in
//! [`render`](super::render).)

use std::sync::Arc;

use gpui::{App, AppContext as _, Context, Entity, KeyBinding, prelude::*};
use gpui_component::button::Button;
use gpui_component::popover::Popover;

use crate::state::{DevToolsState, HostInfo, PaneTarget};
use crate::views::{
    ComponentTreeView, LogViewerView, NetworkInspectorView, SignalGraphView, TimelineView,
    VmInspectorView,
};

use super::{FocusSearch, InspectSignal, JumpToLive, StepBack, StepForward, TogglePane};

/// The root DevTools window, owning the shared [`DevToolsState`] and the four
/// debugger panes. The panes are created **once** in [`DevToolsRoot::new`] and
/// stored as entities; `render` only references them (gpui views must not be
/// re-created on every frame).
///
/// The window's outermost view is a gpui-component [`Root`](gpui_component::Root)
/// (required by gpui-component for its overlay/dialog layers), and this struct
/// is the content rendered inside it.
pub(super) struct DevToolsRoot {
    pub(super) state: Arc<DevToolsState>,
    pub(super) last_len: usize,
    pub(super) last_host: Option<HostInfo>,
    /// Whether we've already surfaced the "host connected" notification, so we
    /// only fire it once per attach (not on every telemetry refresh).
    pub(super) connect_notified: bool,
    pub(super) vm: Entity<VmInspectorView>,
    pub(super) signals: Entity<SignalGraphView>,
    pub(super) tree: Entity<ComponentTreeView>,
    pub(super) timeline: Entity<TimelineView>,
    pub(super) logs: Entity<LogViewerView>,
    pub(super) net: Entity<NetworkInspectorView>,
}

/// Requests a fresh animation frame on the active window, so a mutation to
/// the `Arc<DevToolsState>` (which is not a gpui `Entity` and produces no
/// observer notification) is reflected on the next paint. Call after every
/// keyboard-action state mutation.
fn request_repaint(cx: &mut gpui::App) {
    if let Some(window) = cx.active_window() {
        let _ = window.update(cx, |_, window, _| window.request_animation_frame());
    }
}

impl DevToolsRoot {
    pub(super) fn new(state: Arc<DevToolsState>, cx: &mut Context<'_, Self>) -> Self {
        // The ingest loop runs on a background tokio runtime (see `run_app`) and
        // cannot call into gpui directly. The root view's `render` re-arms a
        // per-frame paint while new telemetry is arriving (or the host identity
        // changes), which re-reads the shared state and repaints every pane. This
        // avoids any cross-thread `AsyncApp` capture (which this pinned gpui
        // version's spawn trait rejects) and keeps the views live without polling.
        let vm = cx.new(|_| VmInspectorView::new(state.clone()));
        let signals = cx.new(|_| SignalGraphView::new(state.clone()));
        let tree = cx.new(|_| ComponentTreeView::new(state.clone()));
        let timeline = cx.new(|cx| TimelineView::new(state.clone(), cx));
        let logs = cx.new(|_| LogViewerView::new(state.clone()));
        let net = cx.new(|_| NetworkInspectorView::new(state.clone()));
        // Clone of `tree` for the keyboard handler below (the original is moved
        // into `Self` and thus no longer accessible here).
        let tree_for_focus = tree.clone();
        // The root entity, captured by the global action handlers so they can
        // reach shared state without re-entering the view during an event.
        let root = cx.entity();

        // Register keyboard shortcuts (roadmap §3). Bindings are global; the
        // handlers below react to the dispatched actions and mutate shared
        // state, then repaint. Time-travel shortcuts step/jump the scrubber;
        // `cmd-f` focuses the component-tree search; `cmd-1..6` toggle panes.
        macro_rules! key {
            ($suffix:literal) => {
                if cfg!(target_os = "macos") {
                    concat!("cmd-", $suffix)
                } else {
                    concat!("ctrl-", $suffix)
                }
            };
        }
        cx.bind_keys(vec![
            KeyBinding::new(key!("["), StepBack, None),
            KeyBinding::new(key!("]"), StepForward, None),
            KeyBinding::new(key!("\\"), JumpToLive, None),
            KeyBinding::new(key!("f"), FocusSearch, None),
            KeyBinding::new(
                key!("1"),
                TogglePane {
                    target: PaneTarget::Tree,
                },
                None,
            ),
            KeyBinding::new(
                key!("2"),
                TogglePane {
                    target: PaneTarget::Logs,
                },
                None,
            ),
            KeyBinding::new(
                key!("3"),
                TogglePane {
                    target: PaneTarget::Network,
                },
                None,
            ),
            KeyBinding::new(
                key!("4"),
                TogglePane {
                    target: PaneTarget::Vm,
                },
                None,
            ),
            KeyBinding::new(
                key!("5"),
                TogglePane {
                    target: PaneTarget::Signals,
                },
                None,
            ),
            KeyBinding::new(
                key!("6"),
                TogglePane {
                    target: PaneTarget::Timeline,
                },
                None,
            ),
        ]);
        // Time-travel stepping: read the current scrub index (None = live edge)
        // and step within the timeline bounds.
        let root_step_back = root.clone();
        App::on_action(cx, move |_: &StepBack, cx: &mut App| {
            let state = root_step_back.read(cx).state.clone();
            let len = state.timeline_len();
            if len == 0 {
                return;
            }
            let cur = state.scrub_index().unwrap_or(len - 1);
            let next = cur.saturating_sub(1);
            state.set_scrub_index(Some(next));
            // Audit fix: keyboard actions mutate the Arc<DevToolsState>, which
            // is not a gpui Entity — nothing notifies observers, so the UI
            // did not repaint until unrelated telemetry arrived. Request a
            // fresh frame so the timeline scrubber / VM inspector / signal
            // view all reflect the new index immediately.
            request_repaint(cx);
        });
        let root_step_fwd = root.clone();
        App::on_action(cx, move |_: &StepForward, cx: &mut App| {
            let state = root_step_fwd.read(cx).state.clone();
            let len = state.timeline_len();
            if len == 0 {
                return;
            }
            let cur = state.scrub_index().unwrap_or(len - 1);
            let next = (cur + 1).min(len - 1);
            state.set_scrub_index(Some(next));
            request_repaint(cx);
        });
        let root_jump = root.clone();
        App::on_action(cx, move |_: &JumpToLive, cx: &mut App| {
            let state = root_jump.read(cx).state.clone();
            state.set_scrub_index(None);
            request_repaint(cx);
        });
        // Focus the component-tree search box.
        App::on_action(cx, move |_: &FocusSearch, cx: &mut App| {
            if let Some(window) = cx.active_window() {
                let tree = tree_for_focus.clone();
                let _ = window.update(cx, move |_, window, cx| {
                    tree.update(cx, |tree, cx| tree.focus_search(window, cx));
                });
            }
        });
        // Toggle pane visibility (cmd-1..6).
        let root_toggle = root.clone();
        App::on_action(cx, move |action: &TogglePane, cx: &mut App| {
            let state = root_toggle.read(cx).state.clone();
            state.toggle_pane(action.target);
            request_repaint(cx);
        });
        // Inspect a signal from a right-click context menu (roadmap §3).
        let root_inspect = root.clone();
        App::on_action(cx, move |action: &InspectSignal, cx: &mut App| {
            let state = root_inspect.read(cx).state.clone();
            let id = action.id;
            state.set_selected_signal(id);
            request_repaint(cx);
        });

        Self {
            state: state.clone(),
            last_len: 0,
            last_host: None,
            connect_notified: false,
            vm,
            signals,
            tree,
            timeline,
            logs,
            net,
        }
    }

    /// The current host identity, formatted for display.
    /// Renders the host picker when more than one host is connected.
    pub(super) fn host_picker(&self, cx: &mut Context<'_, Self>) -> gpui::AnyElement {
        let keys = self.state.host_keys();
        if keys.len() <= 1 {
            return gpui::div().into_any_element();
        }
        let state = self.state.clone();
        let this = cx.entity();
        let current_label = self
            .state
            .selected_host_key()
            .map_or_else(|| self.state.effective_host_key().label(), |k| k.label());

        Popover::new("host-picker")
            .trigger(Button::new("host-picker-trigger").label(format!("Host: {current_label}")))
            .content(move |_popover_cx, _window, _cx| {
                let state = state.clone();
                let this = this.clone();
                let mut col = gpui::div().flex().flex_col();
                for k in keys.iter() {
                    let k_label = k.label();
                    let k_clone = k.clone();
                    let state = state.clone();
                    let this = this.clone();
                    let is_selected = state.selected_host_key().as_ref() == Some(k);
                    col = col.child(
                        Button::new(gpui::ElementId::from(format!("host-{}", k_label)))
                            .label(format!(
                                "{} {}",
                                if is_selected { "✓" } else { " " },
                                k_label
                            ))
                            .on_click(move |_ev, _win, cx| {
                                state.select_host(k_clone.clone());
                                this.update(cx, |_, cx| cx.notify());
                            }),
                    );
                }
                col
            })
            .into_any_element()
    }

    pub(super) fn host_label(&self) -> Option<String> {
        self.state.host_info().map(|h| h.label())
    }
}
