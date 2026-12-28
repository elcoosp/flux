//! Delta-frame seeds (FLUX-088 slice 46): every patch tag, every value
//! variant, a string delta, and the signal-meta-flagged variant (ADR-0027
//! trailing section) — built through the production `Frame::delta` API.

use std::path::Path;

use flux_ir_serde::{Frame, NodeSignalMeta, FLAG_NODE_HAS_SIGNAL_DEPS};
use flux_syntax::{
    Child, ClosureRef, NodeKind, Patch, PropDiff, Props, SignalId, StringId, Value,
};

use super::init_frames::Shared;

/// Emits both Delta seeds (full patchset + signal-meta).
pub fn emit(dir: &Path, shared: &Shared) {
    let span = shared.span;
    let patches = vec![
        Patch::Replace {
            id: 7,
            node: flux_syntax::NodeRef {
                id: 7,
                kind: NodeKind::Component,
                component_id: 3,
                props: Props::from_fields(vec![
                    (0u16, Value::Int(12)),
                    (1u16, Value::Str(StringId::from(4u32))),
                    (2u16, Value::List(vec![Value::Bool(true), Value::Null])),
                    (3u16, Value::Record(vec![(0u16, Value::Float(3.5))])),
                ]),
                children: vec![
                    Child::Node(8),
                    Child::Splice {
                        items: vec![(1, 9), (2, 10)],
                    },
                ],
                handlers: vec![5u32],
                span,
            },
        },
        Patch::Update {
            id: 11,
            props_diff: PropDiff {
                changes: vec![
                    (0u16, Value::Int(99)),
                    (1u16, Value::Str(StringId::from(2u32))),
                ],
                removals: vec![3u16, 4u16],
            },
        },
        Patch::Insert {
            parent: 1,
            index: 2,
            node: flux_syntax::NodeRef {
                id: 20,
                kind: NodeKind::Primitive,
                component_id: 9,
                props: Props::default(),
                children: vec![],
                handlers: vec![],
                span,
            },
        },
        Patch::Remove { id: 21 },
        Patch::Reorder {
            parent: 2,
            keys: vec![30, 31, 32],
        },
        Patch::Handler {
            id: 40,
            closure: ClosureRef {
                hash: 0xABCD,
                bytecode_offset: 4,
                bytecode_len: 8,
                captured_signals: vec![SignalId::from(1u32), SignalId::from(2u32)],
                span,
                excerpt: None,
            },
        },
        Patch::Reattach {
            old_id: 50,
            new_id: 51,
            node: flux_syntax::NodeRef {
                id: 51,
                kind: NodeKind::Primitive,
                component_id: 9,
                props: Props::from_fields(vec![(0u16, Value::Int(3))]),
                children: vec![],
                handlers: vec![],
                span,
            },
        },
    ];
    let delta = Frame::delta(
        0x1234,
        0,
        &patches,
        &[(StringId::from(1u32), "hello".to_string())],
        &[],
        &[],
    )
    .to_bytes();
    super::emit(dir, "delta_full_patchset", &delta);

    let meta = vec![NodeSignalMeta {
        node_id: 1,
        deps: vec![SignalId::from(2u32), SignalId::from(3u32)],
        thunk: None,
        layout: vec![5u16, 6u16],
        item_slot: None,
    }];
    let delta_meta = Frame::delta(1, FLAG_NODE_HAS_SIGNAL_DEPS, &[], &[], &[], &meta).to_bytes();
    super::emit(dir, "delta_signal_meta", &delta_meta);
}
