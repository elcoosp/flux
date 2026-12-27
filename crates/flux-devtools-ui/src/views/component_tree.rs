//! Component tree view (spec §5.3): the shadow-tree node hierarchy.
//!
//! # Module layout (FLUX-088, split of the former 462-line monolith)
//!
//! This file is the view façade — the [`ComponentTreeView`] entity, its
//! interaction handlers (`toggle` / `focus_search` / `toggle_all`), the pane
//! renderer and the gpui [`Render`] impl — and the per-responsibility modules
//! keep the split invisible to every consumer:
//!
//! - [`tree`] — the reconstructed [`TreeNode`] model: parent-link resolution
//!   over the flat `view_frames` snapshot plus the live search filter.
//! - [`rows`] — one tree row and the recursive row renderer.
//! - [`tests`] — the view's unit tests.

use std::collections::HashSet;
use std::sync::Arc;

use gpui::{
    AnyElement, ClickEvent, Context, Entity, Focusable, IntoElement, Render, Window, prelude::*, px,
};
use gpui_component::ActiveTheme as _;
use gpui_component::button::Button;
use gpui_component::input::{Input, InputEvent, InputState};

use crate::row::{empty_row, into_any, rows_column};
use crate::state::DevToolsState;

mod rows;
#[cfg(test)]
mod tests;
mod tree;

use tree::TreeNode;

/// Renders the live component tree as an indented, collapsible hierarchy
/// (depth → left padding; a chevron marks each branch). Clicking a branch row
/// toggles its children. Each row shows the resolved component name (e.g.
/// `Column`, `Button`) plus the node id and, when known, geometry.
pub struct ComponentTreeView {
    state: Arc<DevToolsState>,
    /// Node ids whose subtrees are currently collapsed (children hidden).
    collapsed: HashSet<u32>,
    /// Live search box entity (lazily created on first render, which owns the
    /// window/`cx` needed to construct an `InputState`).
    search: Option<Entity<InputState>>,
    /// The current search query; when non-empty the tree is filtered to nodes
    /// whose component name matches (case-insensitive), keeping any branch that
    /// has a matching descendant.
    query: String,
    /// Retained subscription so the search box input stays observed.
    _search_sub: Option<gpui::Subscription>,
    /// Last tree node count logged, to throttle the population probe.
    last_tree_len: usize,
}

impl ComponentTreeView {
    /// Creates the view bound to the shared state.
    pub fn new(state: Arc<DevToolsState>) -> Self {
        Self {
            state,
            collapsed: HashSet::new(),
            search: None,
            query: String::new(),
            _search_sub: None,
            last_tree_len: usize::MAX,
        }
    }

    /// Toggles the collapsed state of `node_id` and repaints the pane.
    fn toggle(&mut self, node_id: u32, cx: &mut Context<'_, Self>) {
        if cfg!(debug_assertions) {
            eprintln!("[DT-COLLAPSE] toggle called for node {node_id}");
        }
        if self.collapsed.contains(&node_id) {
            self.collapsed.remove(&node_id);
        } else {
            self.collapsed.insert(node_id);
        }
        if cfg!(debug_assertions) {
            eprintln!(
                "[DT-COLLAPSE] collapsed now = {:?}",
                self.collapsed.iter().collect::<Vec<_>>()
            );
        }
        cx.notify();
    }

    /// Focuses the component-tree search box. Safe to call before the search
    /// input has been lazily created: it triggers one render (which builds the
    /// `InputState`) and then focuses it on the following frame.
    pub fn focus_search(&self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if self.search.is_none() {
            // Force the search box into existence, then focus next frame.
            cx.notify();
            let this = cx.entity();
            window.defer(cx, move |window, cx| {
                this.update(cx, |this, cx| {
                    if let Some(input) = this.search.as_ref() {
                        input.focus_handle(cx).focus(window, cx);
                    }
                });
            });
        } else if let Some(input) = self.search.as_ref() {
            input.focus_handle(cx).focus(window, cx);
        }
    }

    /// Collapses or expands every branch in the tree (used by the header
    /// "Toggle all" button). If any branch is currently expanded it collapses
    /// all of them; otherwise it expands all.
    fn toggle_all(&mut self, cx: &mut Context<'_, Self>) {
        if cfg!(debug_assertions) {
            eprintln!("[DT-COLLAPSE] toggle_all called");
        }
        let tree = self.tree();
        let mut branches: Vec<u32> = Vec::new();
        fn collect(nodes: &[TreeNode], out: &mut Vec<u32>) {
            for n in nodes {
                if !n.children.is_empty() {
                    out.push(n.frame.node_id);
                    collect(&n.children, out);
                }
            }
        }
        collect(&tree, &mut branches);
        let any_expanded = branches.iter().any(|id| !self.collapsed.contains(id));
        for id in &branches {
            if any_expanded {
                self.collapsed.insert(*id);
            } else {
                self.collapsed.remove(id);
            }
        }
        if cfg!(debug_assertions) {
            eprintln!(
                "[DT-COLLAPSE] toggle_all -> {} branches, collapsed={any_expanded}",
                branches.len()
            );
        }
        cx.notify();
    }

    /// Renders the view as a standalone pane.
    pub fn render_pane(
        &mut self,
        window: &mut Window,
        this: Entity<Self>,
        cx: &mut Context<'_, Self>,
    ) -> AnyElement {
        // Lazily build the search box on first render (we need `window`/`cx`
        // here, which `new` doesn't have). Subscribe once so typing repaints;
        // the query is read live from the input below.
        if self.search.is_none() {
            let input = cx.new(|cx| InputState::new(window, cx).placeholder("Search components…"));
            self._search_sub = Some(cx.subscribe(
                &input,
                move |_this: &mut Self, _entity: Entity<InputState>, _ev: &InputEvent, cx| {
                    // The input updates its own state on change; repaint so the
                    // live query read below reflects the typed text.
                    cx.notify();
                },
            ));
            self.search = Some(input);
        }
        // Read the live query from the input (authoritative source of truth).
        if let Some(input) = self.search.as_ref() {
            self.query = input.read(cx).value().to_string();
        }

        let tree = self.tree();
        if tree.is_empty() {
            return into_any(empty_row(if self.query.is_empty() {
                "No layout frames received yet."
            } else {
                "No nodes match your search."
            }));
        }
        // Throttled population probe (debug only): confirm telemetry reaches the
        // tree with a stable node count.
        let total: usize = tree.iter().map(|r| 1 + r.children.len()).sum();
        if total != self.last_tree_len {
            self.last_tree_len = total;
            if cfg!(debug_assertions) {
                eprintln!("[DT-TREE] populated roots={} nodes={}", tree.len(), total);
            }
        }
        let mut rows: Vec<AnyElement> = Vec::new();
        self.render_tree(&tree, 0, this.clone(), cx, &mut rows);
        // Search box (debounced filter by component name) on top, then the
        // "Toggle all" button. Both sit in the header row above the tree.
        let search_box = gpui::div()
            .flex()
            .flex_row()
            .items_center()
            .w_full()
            .min_w(px(0.))
            .child(Input::new(self.search.as_ref().unwrap()));
        // Header with a real button (proves the click path works independent of
        // row-level hit-testing) that collapses/expands every branch at once.
        let header = gpui::div().flex().flex_row().items_center().child(
            Button::new("ct-toggle-all")
                .label("Toggle all")
                .ml(px(8.))
                .px(px(12.))
                .py(px(6.))
                .h_auto()
                .text_sm()
                .on_click(move |_event: &ClickEvent, _window, cx| {
                    // Defer the state mutation: the click handler runs while
                    // this entity is already mid-update, so a direct
                    // re-entrant `update` would panic and blank the pane
                    // (the button "disappears"). `App::defer` runs it after
                    // the current event settles — the safe gpui pattern.
                    let this = this.clone();
                    cx.defer(move |cx| {
                        this.update(cx, |this, cx| this.toggle_all(cx));
                    });
                }),
        );
        let content: Vec<AnyElement> = vec![
            into_any(search_box),
            into_any(header),
            into_any(rows_column(rows)),
        ];
        // Background color and overflow clipping for clean pane isolation.
        gpui::div()
            .flex()
            .flex_col()
            .flex_1()
            .overflow_hidden()
            .bg(cx.theme().background)
            .child(rows_column(content))
            .into_any_element()
    }
}

impl Render for ComponentTreeView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        self.render_pane(window, cx.entity(), cx)
    }
}
