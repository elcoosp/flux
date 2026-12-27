//! Dispatch unit tests, moved verbatim from the monolith (FLUX-088).

use super::*;
use flux_ir::ArenaBuilder;
use flux_syntax::{ComponentId, NodeKind, Props, Span, Value};

fn pack_node(builder: &mut ArenaBuilder, id: u32, props: Vec<(u16, Value)>) {
    builder.pack(flux_ir::Node {
        id: NodeId::from(id),
        kind: NodeKind::Primitive,
        component_id: ComponentId::from(0u32),
        props: Props::from_fields(
            props
                .into_iter()
                .map(|(i, v)| (flux_syntax::PropIdx::from(i), v))
                .collect(),
        ),
        children: vec![],
        handlers: vec![],
        span: Span::new(0, 0, 0),
    });
}

fn fixture_arena() -> flux_ir::IRArena {
    let mut b = ArenaBuilder::new();
    // Text reading `count`.
    pack_node(&mut b, 1, vec![(0, Value::Str(10))]); // text: "tapped N times"
    // Button (no signal read).
    pack_node(&mut b, 2, vec![(0, Value::Str(11))]); // text: "Increment"
    // Another text reading `count` too (independent of node 1).
    pack_node(&mut b, 3, vec![(0, Value::Str(12))]);
    // A label reading a different signal `theme`.
    pack_node(&mut b, 4, vec![(0, Value::Str(13))]);
    b.finish()
}

fn fixture_deps() -> Vec<NodeSignalDeps> {
    vec![
        NodeSignalDeps {
            id: NodeId::from(1u32),
            signal_deps: vec![SignalId::from(100u32)],
        },
        NodeSignalDeps {
            id: NodeId::from(2u32),
            signal_deps: vec![],
        },
        NodeSignalDeps {
            id: NodeId::from(3u32),
            signal_deps: vec![SignalId::from(100u32)],
        },
        NodeSignalDeps {
            id: NodeId::from(4u32),
            signal_deps: vec![SignalId::from(200u32)],
        },
    ]
}

#[test]
fn dependents_index_maps_each_signal_to_readers() {
    let mut index = DependencyIndex::default();
    index.rebuild(&fixture_deps());

    assert!(index.is_active(), "index active once any node has deps");
    assert_eq!(index.edge_count(), 3, "two edges on 100, one on 200");
    assert_eq!(
        index.dependents_of(&[SignalId::from(100u32)]),
        BTreeSet::from([NodeId::from(1u32), NodeId::from(3u32)]),
    );
    assert_eq!(
        index.dependents_of(&[SignalId::from(200u32)]),
        BTreeSet::from([NodeId::from(4u32)]),
    );
    assert!(
        index.dependents_of(&[SignalId::from(999u32)]).is_empty(),
        "unknown signal hits nothing"
    );
}

#[test]
fn minimal_patch_count_equals_dependents_without_injection() {
    let mut index = DependencyIndex::default();
    index.rebuild(&fixture_deps());
    let arena = fixture_arena();

    let patches =
        emit_minimal_updates(SignalId::from(100u32), &arena, &index).expect("active index emits");

    // |dependents[count]| = 2 → exactly two Update patches, no others.
    assert_eq!(patches.len(), 2, "patch scope must equal |dependents[S]|");
    let ids: BTreeSet<NodeId> = patches
        .iter()
        .map(|p| match p {
            Patch::Update { id, .. } => *id,
            _ => panic!("only Update patches are emitted"),
        })
        .collect();
    assert_eq!(
        ids,
        BTreeSet::from([NodeId::from(1u32), NodeId::from(3u32)])
    );
    assert!(
        ids.iter().all(|id| id != &NodeId::from(2u32)),
        "the non-reading Button is never touched"
    );
}

#[test]
fn minimal_patch_is_state_preserving_update() {
    let mut index = DependencyIndex::default();
    index.rebuild(&fixture_deps());
    let arena = fixture_arena();

    let patches = emit_minimal_updates(SignalId::from(100u32), &arena, &index).unwrap();
    for patch in &patches {
        assert!(
            patch.is_state_preserving(),
            "minimal patches must preserve component state"
        );
        if let Patch::Update { props_diff, .. } = patch {
            assert!(
                !props_diff.changes.is_empty(),
                "each dirty node's current props are re-sent"
            );
        }
    }
}

#[test]
fn unrelated_signal_dirty_set_is_empty() {
    let mut index = DependencyIndex::default();
    index.rebuild(&fixture_deps());

    // Writing a signal nothing reads → no dirty nodes → no patches.
    let dirty = index.dependents_of(&[SignalId::from(999u32)]);
    assert!(dirty.is_empty());
}

#[test]
fn degradation_when_no_signal_deps() {
    let mut index = DependencyIndex::default();
    // Rebuilt from nodes with *no* deps → inactive.
    index.rebuild(&[NodeSignalDeps {
        id: NodeId::from(1u32),
        signal_deps: vec![],
    }]);
    assert!(!index.is_active(), "empty deps → inactive → degrade");

    let arena = fixture_arena();
    let err = emit_minimal_updates(SignalId::from(100u32), &arena, &index)
        .expect_err("inactive index refuses to emit");
    assert!(
        err.is_degradation(),
        "caller must fall back to coarse frame"
    );
    assert_eq!(err, MinimalPatchError::IndexInactive);
}

#[test]
fn dispatch_report_round_trips_over_wire() {
    let report = DispatchReport {
        handler_id: HandlerId::from(7u32),
        written: SignalId::from(100u32),
    };
    let bytes = report.to_bytes();
    let back = DispatchReport::from_bytes(&bytes).expect("decodes");
    assert_eq!(back, report);
    assert_eq!(bytes.len(), 14, "fixed-width frame");
    assert_eq!(bytes[5], FRAME_DISPATCH_REPORT);
}

#[test]
fn dispatch_report_rejects_garbage() {
    assert!(DispatchReport::from_bytes(&[]).is_none());
    assert!(DispatchReport::from_bytes(b"not a frame at all").is_none());
    // Valid magic/version but wrong frame type must be rejected.
    let mut bytes = DispatchReport {
        handler_id: HandlerId::from(1u32),
        written: SignalId::from(2u32),
    }
    .to_bytes();
    bytes[5] = 0x99;
    assert!(DispatchReport::from_bytes(&bytes).is_none());
}

#[test]
fn index_rebuild_replaces_state_not_merges() {
    let mut index = DependencyIndex::default();
    index.rebuild(&fixture_deps());
    assert_eq!(index.edge_count(), 3);
    // A second rebuild with a single node must drop the previous edges.
    index.rebuild(&[NodeSignalDeps {
        id: NodeId::from(9u32),
        signal_deps: vec![SignalId::from(300u32)],
    }]);
    assert_eq!(index.edge_count(), 1);
    assert_eq!(
        index.dependents_of(&[SignalId::from(300u32)]),
        BTreeSet::from([NodeId::from(9u32)])
    );
    assert!(
        index.dependents_of(&[SignalId::from(100u32)]).is_empty(),
        "stale edges from the prior tree are gone"
    );
}
