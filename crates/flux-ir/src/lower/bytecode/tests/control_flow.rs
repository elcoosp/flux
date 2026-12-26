//! Control-flow emission tests: `if`/`else` jump layout and `match`
//! `MATCH_TAG` dispatch, both executed on the real VM.

use flux_parser::{BinOp, Block, BlockItem, Expr, ExprKind, Ident, MatchPatternKind};
use flux_syntax::opcode::raw;
use flux_syntax::{SignalId, StringTable, Value};
use flux_vm_ref::{InMemorySignals, SignalStore, run};

use super::helpers::{assign, count_scope, ident, int, span};
use crate::lower::bytecode::{IrMetadata, compile_handler, variant_tag};

#[test]
fn if_else_emits_cond_jump_and_jump_with_valid_offsets() {
    // `if count > 10 { count = 0 } else { count = count + 1 }`
    let cond = Expr {
        kind: ExprKind::Binary {
            op: BinOp::Gt,
            lhs: Box::new(ident("count")),
            rhs: Box::new(int(10)),
        },
        span: span(),
    };
    let then_block = Block {
        params: vec![],
        items: vec![assign("count", int(0))],
        span: span(),
    };
    let else_block = Block {
        params: vec![],
        items: vec![assign(
            "count",
            Expr {
                kind: ExprKind::Binary {
                    op: BinOp::Add,
                    lhs: Box::new(ident("count")),
                    rhs: Box::new(int(1)),
                },
                span: span(),
            },
        )],
        span: span(),
    };
    let body = Block {
        params: vec![],
        items: vec![BlockItem::Expr(Expr {
            kind: ExprKind::If {
                cond: Box::new(cond),
                then_block: Box::new(then_block),
                else_branch: Some(Box::new(Expr {
                    kind: ExprKind::Lambda {
                        params: vec![],
                        body: Box::new(else_block),
                    },
                    span: span(),
                })),
            },
            span: span(),
        })],
        span: span(),
    };

    let (bytecode, captured) = compile_handler(
        &body,
        &count_scope(),
        &std::collections::HashSet::new(),
        &IrMetadata {
            field_indices: &std::collections::HashMap::new(),
            expr_types: &std::collections::HashMap::new(),
        },
        &mut std::collections::HashMap::new(),
        span(),
        &mut |_s| StringTable::new().intern(_s),
    )
    .expect("compiles");
    assert!(
        captured.contains(&SignalId::from(1u32)),
        "count is captured"
    );

    // Must contain COND_JUMP_NOT and JUMP, and the program must decode + run.
    assert!(
        bytecode.contains(&raw::COND_JUMP_NOT),
        "expected COND_JUMP_NOT in {bytecode:?}"
    );
    assert!(
        bytecode.contains(&raw::JUMP),
        "expected JUMP in {bytecode:?}"
    );

    // The decoder must accept the backpatched offsets (proves they are valid).
    let mut signals = InMemorySignals::from_signals([(SignalId::from(1u32), Value::Int(20))]);
    let out =
        run(&bytecode, &mut signals, &StringTable::new(), Value::Null).expect("vm runs if/else");
    // count (20) > 10 -> then branch -> count = 0.
    assert_eq!(
        signals.read(SignalId::from(1u32)),
        Some(Value::Int(0)),
        "then-branch executed: {out:?}"
    );
}

#[test]
fn match_emits_match_tag_opcodes() {
    // `match status { Loading => count = 0; Ready => count = 1 }`
    // where `status` is a signal (id 2) holding a tagged record.
    let mut scope = count_scope();
    scope.push(("status".to_owned(), SignalId::from(2u32)));

    let scrutinee = ident("status");
    let pattern = |name: &str| flux_parser::MatchPattern {
        kind: MatchPatternKind::Variant {
            name: Ident {
                name: name.to_owned(),
                span: span(),
            },
            fields: vec![],
        },
        span: span(),
    };
    let arms = vec![
        flux_parser::MatchArm {
            pattern: pattern("Loading"),
            body: Expr {
                kind: ExprKind::Lambda {
                    params: vec![],
                    body: Box::new(Block {
                        params: vec![],
                        items: vec![assign("count", int(0))],
                        span: span(),
                    }),
                },
                span: span(),
            },
            span: span(),
        },
        flux_parser::MatchArm {
            pattern: pattern("Ready"),
            body: Expr {
                kind: ExprKind::Lambda {
                    params: vec![],
                    body: Box::new(Block {
                        params: vec![],
                        items: vec![assign("count", int(1))],
                        span: span(),
                    }),
                },
                span: span(),
            },
            span: span(),
        },
    ];
    let body = Block {
        params: vec![],
        items: vec![BlockItem::Expr(Expr {
            kind: ExprKind::Match {
                scrutinee: Box::new(scrutinee),
                arms,
            },
            span: span(),
        })],
        span: span(),
    };

    let (bytecode, _) = compile_handler(
        &body,
        &scope,
        &std::collections::HashSet::new(),
        &IrMetadata {
            field_indices: &std::collections::HashMap::new(),
            expr_types: &std::collections::HashMap::new(),
        },
        &mut std::collections::HashMap::new(),
        span(),
        &mut |_s| StringTable::new().intern(_s),
    )
    .expect("compiles match");
    let match_tags = bytecode.iter().filter(|&&b| b == raw::MATCH_TAG).count();
    assert_eq!(match_tags, 2, "one MATCH_TAG per arm in {bytecode:?}");

    // Drive execution: status = Record([(0, Int(tag(Loading)))]).
    let loading_tag = variant_tag("Loading");
    let status_val = Value::Record(vec![(
        flux_syntax::PropIdx::from(0u16),
        Value::Int(i64::from(loading_tag)),
    )]);
    let mut signals = InMemorySignals::from_signals([
        (SignalId::from(1u32), Value::Int(5)),
        (SignalId::from(2u32), status_val),
    ]);
    let _ = run(&bytecode, &mut signals, &StringTable::new(), Value::Null).expect("vm runs match");
    assert_eq!(
        signals.read(SignalId::from(1u32)),
        Some(Value::Int(0)),
        "Loading arm set count = 0"
    );

    // And the Ready arm.
    let ready_tag = variant_tag("Ready");
    let status_val = Value::Record(vec![(
        flux_syntax::PropIdx::from(0u16),
        Value::Int(i64::from(ready_tag)),
    )]);
    let mut signals = InMemorySignals::from_signals([
        (SignalId::from(1u32), Value::Int(5)),
        (SignalId::from(2u32), status_val),
    ]);
    let _ = run(&bytecode, &mut signals, &StringTable::new(), Value::Null).expect("vm runs match");
    assert_eq!(
        signals.read(SignalId::from(1u32)),
        Some(Value::Int(1)),
        "Ready arm set count = 1"
    );
}
