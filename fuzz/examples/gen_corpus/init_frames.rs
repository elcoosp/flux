//! Init-frame seeds (FLUX-088 slice 46): the full counter tree (nested
//! component + primitive, string table + capabilities) and the handler-closure
//! variant carrying the Gap G1 bytecode transport — built through the
//! production `Frame::init` API.
//!
//! The built [`Shared`] artifacts (root node, string table, span) are returned
//! to the orchestrator because the delta and boundary sections reuse them.

use std::path::Path;

use flux_ir_serde::Frame;
use flux_syntax::{
    Child, HandlerId, NodeKind, Props, SignalId, Span, StringTable, Value,
};


/// Artifacts the later seed sections reuse (built once, in frame order).
pub struct Shared {
    /// The Init frame's root component node.
    pub root: flux_syntax::NodeRef,
    /// The Init frame's string table (`Increment` / `Counter` interned).
    pub table: StringTable,
    /// The source span the closure / patch seeds carry.
    pub span: Span,
}

/// Emits both Init seeds and returns the shared artifacts.
pub fn emit(dir: &Path) -> Shared {
    let mut table = StringTable::new();
    let label = table.intern("Increment");
    let title = table.intern("Counter");
    let root = flux_syntax::NodeRef {
        id: 1,
        kind: NodeKind::Component,
        component_id: 1,
        props: Props::from_fields(vec![
            (0u16, Value::Str(label)),
            (1u16, Value::Int(0)),
            (
                2u16,
                Value::List(vec![Value::Bool(true), Value::Null, Value::Float(1.5)]),
            ),
            (
                3u16,
                Value::Record(vec![(0u16, Value::Str(title)), (1u16, Value::Int(7))]),
            ),
        ]),
        children: vec![
            Child::Node(2),
            Child::Splice {
                items: vec![(0, 3), (1, 4)],
            },
        ],
        handlers: vec![5u32],
        span: Span::new(0, 0, 42),
    };
    let child = flux_syntax::NodeRef {
        id: 2,
        kind: NodeKind::Primitive,
        component_id: 9,
        props: Props::from_fields(vec![(0u16, Value::Str(label))]),
        children: vec![],
        handlers: vec![],
        span: Span::new(0, 10, 20),
    };
    let init = Frame::init(
        &root,
        &[child],
        &[
            (SignalId::from(1u32), Value::Int(0)),
            (SignalId::from(2u32), Value::Float(2.5)),
            (SignalId::from(3u32), Value::Str(title)),
        ],
        &[(0u32, "src/main.flux".to_string())],
        &table,
        &[(flux_syntax::ComponentId::from(1u32), "Counter".to_string())],
        &[],
        &[],
    )
    .to_bytes();
    super::emit(dir, "init_counter_tree", &init);

    let span = Span::new(0, 0, 8);
    let closure = flux_ir::ClosureIR {
        id: HandlerId::from(1u32),
        // Minimal but *valid* (validate_bytecode-accepting) bytecode: a single
        // `RET` opcode (0x00) is a complete, well-formed program.
        bytecode: vec![0x00],
        captured_signals: vec![SignalId::from(1u32)],
        span,
        excerpt: None,
        param_types: vec![],
        return_type: flux_syntax::TypeId::from(0u32),
    };
    let init_closure = Frame::init(&root, &[], &[], &[], &table, &[], &[closure], &[]).to_bytes();
    super::emit(dir, "init_with_closure", &init_closure);

    Shared { root, table, span }
}
