//! Arena fixtures for the `flux_differ` diff benchmarks — the tree builders
//! each bench scenario shapes its input with (FLUX-088 split of the former
//! 321-line monolith: the fixtures live apart from the benchmark harness).
//!
//! Fixtures here deliberately mutate only props/structure and keep node ids
//! source-stable so a benchmark exercises exactly the diff path it claims to.

use flux_ir::{ArenaBuilder, Node};
use flux_syntax::{Child, ComponentId, Key, NodeId, NodeKind, PropIdx, Props, Span, Value};

/// Builds a chain of `n` nodes so there is real structure to reconcile.
pub(crate) fn chain(n: u32) -> flux_ir::IRArena {
    let mut bld = ArenaBuilder::new();
    let mut prev = NodeId::from(1u32);
    for i in 1..=n {
        let id = NodeId::from(i);
        let is_leaf = i == n;
        let child = if is_leaf {
            vec![]
        } else {
            vec![Child::Node(NodeId::from(i + 1))]
        };
        bld.pack(Node {
            id,
            kind: if i == 1 {
                NodeKind::Component
            } else {
                NodeKind::Primitive
            },
            component_id: ComponentId::from(1u32),
            props: Props::from_fields(vec![(PropIdx::from(0u16), Value::Int(i64::from(i)))]),
            children: child,
            handlers: vec![],
            span: Span::new(0, i * 10, i * 10 + 5),
        });
        prev = id;
    }
    let _ = prev;
    bld.finish()
}

/// Builds a wide `n`-node tree (a `Column` with `n` sibling `Text` leaves) so a
/// single-leaf prop edit stays O(changed), not O(tree) (LANE-H, §3.10).
pub(crate) fn wide(n: u32) -> flux_ir::IRArena {
    let mut bld = ArenaBuilder::new();
    let root = NodeId::from(1u32);
    bld.pack(Node {
        id: root,
        kind: NodeKind::Component,
        component_id: ComponentId::from(1u32),
        props: Props::from_fields(vec![]),
        children: (1..=n).map(|i| Child::Node(NodeId::from(1 + i))).collect(),
        handlers: vec![],
        span: Span::new(0, 0, 4),
    });
    for i in 1..=n {
        let id = NodeId::from(1 + i);
        bld.pack(Node {
            id,
            kind: NodeKind::Primitive,
            component_id: ComponentId::from(2u32),
            props: Props::from_fields(vec![(PropIdx::from(0u16), Value::Int(i64::from(i)))]),
            children: vec![],
            handlers: vec![],
            span: Span::new(0, i * 10, i * 10 + 5),
        });
    }
    bld.finish()
}

/// Clones `base` but flips the prop of the final leaf (`1 + n`), modelling a
/// single changed leaf in an otherwise-stable tree.
pub(crate) fn with_changed_leaf(base: &flux_ir::IRArena, n: u32) -> flux_ir::IRArena {
    let mut bld = ArenaBuilder::new();
    // Preserve the root by re-packing it (ids are source-stable, so a plain
    // re-pack reproduces every node; only the edited leaf differs). A missing
    // node cannot happen for arenas this module built; the guard keeps the
    // fixture panic-free (AGENTS.md §2.1) and the bench asserts stay the
    // loud signal if that invariant ever breaks.
    let root = NodeId::from(1u32);
    if let Some(rv) = base.get(root) {
        bld.pack(Node {
            id: root,
            kind: rv.kind(),
            component_id: rv.component_id(),
            props: rv.props(),
            children: (1..=n).map(|i| Child::Node(NodeId::from(1 + i))).collect(),
            handlers: vec![],
            span: rv.span(),
        });
    }
    for i in 1..=n {
        let id = NodeId::from(1 + i);
        if let Some(v) = base.get(id) {
            bld.pack(Node {
                id,
                kind: v.kind(),
                component_id: v.component_id(),
                props: if i == n {
                    Props::from_fields(vec![(
                        PropIdx::from(0u16),
                        Value::Int(i64::from(i) + 1_000_000),
                    )])
                } else {
                    v.props()
                },
                children: vec![],
                handlers: vec![],
                span: v.span(),
            });
        }
    }
    bld.finish()
}

/// Builds a wide `n`-node tree whose `n` leaves are a single `Child::Splice`
/// (modelling a `ForEach` list), so a mid-list 500-item splice exercises the
/// reattach-pairing cold path on a realistic dynamic list (FLUX-079).
pub(crate) fn spliced(n: u32) -> flux_ir::IRArena {
    let mut bld = ArenaBuilder::new();
    let root = NodeId::from(1u32);
    let items: Vec<(Key, NodeId)> = (1..=n)
        .map(|i| (Key::from(u64::from(i)), NodeId::from(1 + i)))
        .collect();
    bld.pack(Node {
        id: root,
        kind: NodeKind::Component,
        component_id: ComponentId::from(1u32),
        props: Props::from_fields(vec![]),
        children: vec![Child::Splice { items }],
        handlers: vec![],
        span: Span::new(0, 0, 4),
    });
    for i in 1..=n {
        let id = NodeId::from(1 + i);
        bld.pack(Node {
            id,
            kind: NodeKind::Primitive,
            component_id: ComponentId::from(2u32),
            props: Props::from_fields(vec![(PropIdx::from(0u16), Value::Int(i64::from(i)))]),
            children: vec![],
            handlers: vec![],
            span: Span::new(0, i * 10, i * 10 + 5),
        });
    }
    bld.finish()
}

/// Returns a copy of `base` whose splice drops the 500 items `[offset..offset+500)`
/// and appends 500 fresh items at the tail — a large list splice, the workload
/// FLUX-079's precompute targets. The surviving items keep their ids (so the
/// reattach pairing must run), and the new tail items must each resolve their
/// parent/index through the precomputed map.
pub(crate) fn with_spliced_append(
    base: &flux_ir::IRArena,
    n: u32,
    offset: u32,
    count: u32,
) -> flux_ir::IRArena {
    let mut bld = ArenaBuilder::new();
    let root = NodeId::from(1u32);
    let kept: Vec<(Key, NodeId)> = (1..=n)
        .filter(|i| !(*i > offset && *i <= offset + count))
        .map(|i| (Key::from(u64::from(i)), NodeId::from(1 + i)))
        .collect();
    let appended: Vec<(Key, NodeId)> = (0..count)
        .map(|k| {
            let id = NodeId::from(1 + n + k);
            (Key::from(u64::from(1 + n + k)), id)
        })
        .collect();
    let mut items = kept;
    items.extend(appended);
    bld.pack(Node {
        id: root,
        kind: NodeKind::Component,
        component_id: ComponentId::from(1u32),
        props: Props::from_fields(vec![]),
        children: vec![Child::Splice { items }],
        handlers: vec![],
        span: Span::new(0, 0, 4),
    });
    for i in 1..=n {
        if i > offset && i <= offset + count {
            continue;
        }
        let id = NodeId::from(1 + i);
        if let Some(v) = base.get(id) {
            bld.pack(Node {
                id,
                kind: v.kind(),
                component_id: v.component_id(),
                props: v.props(),
                children: vec![],
                handlers: vec![],
                span: v.span(),
            });
        }
    }
    for k in 0..count {
        let id = NodeId::from(1 + n + k);
        bld.pack(Node {
            id,
            kind: NodeKind::Primitive,
            component_id: ComponentId::from(2u32),
            props: Props::from_fields(vec![(
                PropIdx::from(0u16),
                Value::Int(i64::from(1u32 + n + k)),
            )]),
            children: vec![],
            handlers: vec![],
            span: Span::new(0, 0, 4),
        });
    }
    bld.finish()
}
