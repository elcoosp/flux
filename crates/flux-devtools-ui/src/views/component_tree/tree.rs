//! The reconstructed component-tree model for
//! [`ComponentTreeView`](super::ComponentTreeView) — parent-link resolution
//! over the state's flat `view_frames` snapshot plus the live search filter.
//! (FLUX-088 split: the model lives apart from the interaction/row-rendering
//! façade so reconstruction is unit-testable without any rendering concerns.)

use std::collections::{HashMap, HashSet};

use crate::time_travel::ViewFrame;

use super::ComponentTreeView;

/// A node in the reconstructed component tree (parent links resolved).
pub(crate) struct TreeNode {
    /// The frame this node renders (name, geometry, ids).
    pub(crate) frame: ViewFrame,
    /// Resolved children, in report order.
    pub(crate) children: Vec<TreeNode>,
}

impl ComponentTreeView {
    /// Reconstructs the nested tree from the flat `view_frames` (parent links).
    pub(super) fn tree(&self) -> Vec<TreeNode> {
        let live = self.state.live_snapshot();
        let frames = &live.view_frames;
        let mut children: HashMap<u32, Vec<ViewFrame>> = HashMap::new();
        let mut ids = Vec::new();
        for vf in frames {
            ids.push(vf.node_id);
            children.entry(vf.parent_id).or_default().push(vf.clone());
        }
        let known: HashSet<u32> = ids.iter().copied().collect();
        // A node is a root if its parent is the synthetic root (0) or a node that
        // was never reported (phantom parent — e.g. the host's top container).
        let roots: Vec<ViewFrame> = frames
            .iter()
            .filter(|vf| vf.parent_id == 0 || !known.contains(&vf.parent_id))
            .cloned()
            .collect();
        fn build(vf: &ViewFrame, children: &HashMap<u32, Vec<ViewFrame>>) -> TreeNode {
            let kids = children
                .get(&vf.node_id)
                .map(|v| v.iter().map(|c| build(c, children)).collect::<Vec<_>>())
                .unwrap_or_default();
            TreeNode {
                frame: vf.clone(),
                children: kids,
            }
        }
        let built: Vec<TreeNode> = roots.iter().map(|r| build(r, &children)).collect();
        if self.query.is_empty() {
            return built;
        }
        // Filter: keep a node if its name matches, or any descendant matches.
        let q = self.query.to_lowercase();
        fn matches(node: &TreeNode, q: &str) -> bool {
            let name_match = node
                .frame
                .component_name
                .as_deref()
                .map(|n| n.to_lowercase().contains(q))
                .unwrap_or(false);
            let child_match = node.children.iter().any(|c| matches(c, q));
            name_match || child_match
        }
        fn prune(nodes: &[TreeNode], q: &str) -> Vec<TreeNode> {
            nodes
                .iter()
                .filter(|n| matches(n, q))
                .map(|n| TreeNode {
                    frame: n.frame.clone(),
                    children: prune(&n.children, q),
                })
                .collect()
        }
        prune(&built, &q)
    }
}
