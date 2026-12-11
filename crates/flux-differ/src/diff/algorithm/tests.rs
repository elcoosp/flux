//! Tests extracted from the parent module (see `#[cfg(test)] mod tests;`
//! in the parent file) to keep production files within the 300-line limit.

use super::*;
use flux_ir::{ArenaBuilder, Node};
use flux_syntax::{Child, ComponentId, NodeId, NodeKind, Props, Span};

fn build_tree(root_id: u32, root_kind: NodeKind, children: &[(u32, NodeKind)]) -> flux_ir::IRArena {
    let mut b = ArenaBuilder::new();
    let root = Node {
        id: NodeId::from(root_id),
        kind: root_kind,
        component_id: ComponentId::from(0u32),
        props: Props::from_fields(vec![]),
        children: children
            .iter()
            .map(|(cid, _)| Child::Node(NodeId::from(*cid)))
            .collect(),
        handlers: vec![],
        span: Span::new(0, 0, 10),
    };
    b.pack(root);
    for (cid, kind) in children {
        let child = Node {
            id: NodeId::from(*cid),
            kind: *kind,
            component_id: ComponentId::from(*cid),
            props: Props::from_fields(vec![]),
            children: vec![],
            handlers: vec![],
            span: Span::new(0, 10, 20),
        };
        b.pack(child);
    }
    b.finish()
}

#[test]
fn multi_insert_emits_ascending_indices_per_parent() {
    let old = build_tree(1, NodeKind::Component, &[(2, NodeKind::Primitive)]);
    let new = build_tree(
        1,
        NodeKind::Component,
        &[
            (3, NodeKind::Primitive),
            (4, NodeKind::Primitive),
            (2, NodeKind::Primitive),
        ],
    );
    let patches = diff(&old, &new);
    let inserts: Vec<(u32, u32)> = patches
        .iter()
        .filter_map(|p| match p {
            Patch::Insert { parent, index, .. } => Some(((*parent), u32::from(*index))),
            _ => None,
        })
        .collect();
    let mut sorted = inserts.clone();
    sorted.sort();
    assert_eq!(
        inserts, sorted,
        "inserts must be emitted in (parent, index) order (audit C8)"
    );
}

#[test]
fn new_root_component_is_inserted_on_hot_reload() {
    let old = build_tree(1, NodeKind::Component, &[]);
    let mut b = ArenaBuilder::new();
    b.pack(Node {
        id: NodeId::from(1u32),
        kind: NodeKind::Component,
        component_id: ComponentId::from(1u32),
        props: Props::from_fields(vec![]),
        children: vec![],
        handlers: vec![],
        span: Span::new(0, 0, 10),
    });
    b.pack(Node {
        id: NodeId::from(2u32),
        kind: NodeKind::Component,
        component_id: ComponentId::from(2u32),
        props: Props::from_fields(vec![]),
        children: vec![],
        handlers: vec![],
        span: Span::new(0, 10, 20),
    });
    let new = b.finish();
    let patches = diff(&old, &new);
    assert!(
        patches.iter().any(|p| matches!(p, Patch::Insert { .. })),
        "a newly added top-level component must produce an Insert patch (audit C9)"
    );
}
