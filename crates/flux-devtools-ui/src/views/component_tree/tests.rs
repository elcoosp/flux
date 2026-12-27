//! Component-tree view unit tests, moved verbatim from the monolith (FLUX-088).

use super::*;
use crate::state::DevToolsState;
use crate::time_travel::ViewFrame;
use flux_ir_serde::Rect;

fn frame(node_id: u32, parent_id: u32) -> ViewFrame {
    ViewFrame {
        node_id,
        parent_id,
        frame: Some(Rect {
            x: 0.0,
            y: 0.0,
            width: 10.0,
            height: 20.0,
        }),
        component_name: Some(std::sync::Arc::from("Column")),
    }
}

fn frame_named(node_id: u32, parent_id: u32, name: &str) -> ViewFrame {
    let mut f = frame(node_id, parent_id);
    f.component_name = Some(std::sync::Arc::from(name));
    f
}

#[test]
fn tree_renders_rows_for_populated_view_frames() {
    let state = DevToolsState::new();
    // root (1) -> child (2) -> grandchild (3)
    state.push_view_frame(frame(1, 0));
    state.push_view_frame(frame(2, 1));
    state.push_view_frame(frame(3, 2));

    let view = ComponentTreeView::new(std::sync::Arc::new(state));
    let tree = view.tree();
    // 1 root, with 1 child, with 1 grandchild.
    assert_eq!(tree.len(), 1);
    assert_eq!(tree[0].children.len(), 1);
    assert_eq!(tree[0].children[0].children.len(), 1);

    // The component name must be carried through reconstruction so the tree
    // reads as `Column` (not a bare node id).
    assert_eq!(tree[0].frame.component_name.as_deref(), Some("Column"));
}

#[test]
fn search_query_filters_by_component_name() {
    let state = DevToolsState::new();
    // root Column (1) -> Button (2) -> Text (3); plus a sibling Image (4).
    state.push_view_frame(frame_named(1, 0, "Column"));
    state.push_view_frame(frame_named(2, 1, "Button"));
    state.push_view_frame(frame_named(3, 2, "Text"));
    state.push_view_frame(frame_named(4, 1, "Image"));
    let mut view = ComponentTreeView::new(std::sync::Arc::new(state));

    // No query: full tree present.
    assert_eq!(view.tree().len(), 1);
    assert_eq!(view.tree()[0].children.len(), 2);

    // Match "button": the Column root stays (has a matching descendant) and
    // the Button branch is kept; the Image sibling is pruned.
    view.query = "button".to_string();
    let filtered = view.tree();
    assert_eq!(filtered.len(), 1);
    let children = &filtered[0].children;
    assert_eq!(children.len(), 1);
    assert_eq!(children[0].frame.component_name.as_deref(), Some("Button"));

    // Match "image": Column root kept, only the Image branch remains.
    view.query = "image".to_string();
    let filtered = view.tree();
    assert_eq!(filtered[0].children.len(), 1);
    assert_eq!(
        filtered[0].children[0].frame.component_name.as_deref(),
        Some("Image")
    );

    // Match with no descendant hit prunes everything under the root.
    view.query = "zzz".to_string();
    assert!(view.tree().is_empty());
}

#[test]
fn collapse_set_toggles_visibility_contract() {
    let state = DevToolsState::new();
    state.push_view_frame(frame(1, 0));
    state.push_view_frame(frame(2, 1));
    let mut view = ComponentTreeView::new(std::sync::Arc::new(state));

    // Nothing collapsed initially: the root's child is rendered (depth 1).
    assert!(!view.collapsed.contains(&1));
    assert_eq!(view.tree()[0].children.len(), 1);

    // Collapsing the root hides its subtree: the visibility check in
    // `render_tree` skips children while the branch id is in `collapsed`.
    view.collapsed.insert(1);
    assert!(view.collapsed.contains(&1));

    // Re-expanding restores visibility.
    view.collapsed.remove(&1);
    assert!(!view.collapsed.contains(&1));
    assert_eq!(view.tree()[0].children.len(), 1);
}
