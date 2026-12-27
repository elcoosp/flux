//! Row rendering for [`ComponentTreeView`](super::ComponentTreeView): one tree
//! row (chevron, resolved component name, geometry, click-to-toggle) and the
//! recursive renderer that walks the reconstructed
//! [`TreeNode`](super::tree::TreeNode) model. (FLUX-088 split: the row visuals
//! live apart from the view façade's interaction handlers and pane chrome.)

use gpui::{AnyElement, ClickEvent, Context, ElementId, Entity, InteractiveElement, prelude::*};
use gpui_component::ActiveTheme as _;

use crate::row::{into_any, kv_row};

use super::ComponentTreeView;
use super::tree::TreeNode;

impl ComponentTreeView {
    /// A single tree row. Branches (`has_children`) get a `▾`/`▸` chevron that
    /// flips with the collapsed state; leaves get a `•`. Clicking a branch row
    /// (closure captures the node id + this entity) toggles its children. Hover
    /// tints the row with the theme's `muted` color.
    pub(super) fn row(
        &self,
        node: &TreeNode,
        depth: usize,
        this: Entity<Self>,
        cx: &Context<'_, Self>,
    ) -> AnyElement {
        let has_children = !node.children.is_empty();
        let is_collapsed = self.collapsed.contains(&node.frame.node_id);
        let chevron = if !has_children {
            "•"
        } else if is_collapsed {
            "▸"
        } else {
            "▾"
        };
        // Arc<str>::as_deref() yields Option<&str> with no clone; the format!
        // below accepts &str directly.
        let name = node.frame.component_name.as_deref().unwrap_or("(unnamed)");
        let geo = match &node.frame.frame {
            Some(rect) => format!(" [{:.2}×{:.2}]", rect.width, rect.height,),
            None => " [pending]".to_string(),
        };
        let key = format!(
            "{}{} {}{}  #{}",
            "  ".repeat(depth),
            chevron,
            name,
            geo,
            node.frame.node_id,
        );
        let node_id = node.frame.node_id;
        let row = kv_row(key, "").id(ElementId::from(format!("ctrow-{node_id}")));
        let mut row = row;
        if has_children {
            // Give the row a stable element id so it becomes a `Stateful<Div>`,
            // which implements `StatefulInteractiveElement` and thus has a
            // working `.on_click(...)`. (Calling `Div::interactivity().on_click`
            // discards the listener and never fires — the `Button` component
            // uses this `Stateful` pattern, which is what actually works.)
            row = row.on_click(move |_event: &ClickEvent, _window, cx| {
                this.update(cx, |this, cx| this.toggle(node_id, cx));
            });
        }
        let hover_bg = cx.theme().muted;
        into_any(row.hover(|s| s.bg(hover_bg)))
    }

    pub(super) fn render_tree(
        &self,
        nodes: &[TreeNode],
        depth: usize,
        this: Entity<Self>,
        cx: &Context<'_, Self>,
        out: &mut Vec<AnyElement>,
    ) {
        for n in nodes {
            out.push(self.row(n, depth, this.clone(), cx));
            let is_collapsed = self.collapsed.contains(&n.frame.node_id);
            if !n.children.is_empty() && !is_collapsed {
                self.render_tree(&n.children, depth + 1, this.clone(), cx, out);
            }
        }
    }
}
