//! Register-allocation and match-value sensitivity regression tests
//! (audit C1 watermark reuse, audit C4 literal-arm comparison).

use std::collections::{HashMap, HashSet};

use flux_parser::{Block, BlockItem, Expr, ExprKind};
use flux_syntax::opcode::raw;
use flux_syntax::{SignalId, StringTable};

use super::helpers::{
    assert_no_clobbered_const_loads, assign, build_handler_with_n_sequential_increments, ident,
    int, span,
};
use crate::lower::bytecode::context::SignalScope;
use crate::lower::bytecode::{HandlerCtx, IrMetadata, compile_handler_with_params};

/// Regression test for audit C1: a handler that performs many sequential
/// signal updates must compile and produce bytecode where the constant
/// load does NOT clobber the signal-read register before the ADD consumes
/// it. Before C1, the saturating allocator silently aliased r14.
#[test]
fn twenty_sequential_statements_do_not_clobber_registers() {
    let n = 20;
    let items = build_handler_with_n_sequential_increments(n);
    let body = Block {
        params: vec![],
        items,
        span: span(),
    };
    let scope: SignalScope = (0..n)
        .map(|i| (format!("s{i}"), SignalId::from(i as u32 + 1)))
        .collect();
    let result = compile_handler_with_params(
        &body,
        &[],
        &scope,
        &HashSet::new(),
        HandlerCtx {
            metadata: &IrMetadata {
                field_indices: &HashMap::new(),
                expr_types: &HashMap::new(),
            },
            prop_indices: &mut std::collections::HashMap::new(),
            span: span(),
            str_interner: &mut |_s| StringTable::new().intern(_s),
        },
    );
    match result {
        Ok((code, _)) => assert_no_clobbered_const_loads(&code),
        Err(e) => panic!("handler must compile under watermark reuse; got: {e:?}"),
    }
}

/// Regression test for audit C4: literal `match` arms must compare values,
/// not just type tags. `match n { 1 => A, 2 => B, _ => C }` with n = 2
/// must run B's body, not A's.
#[test]
fn literal_match_arms_are_value_sensitive() {
    use flux_parser::{MatchArm, MatchPattern, MatchPatternKind};
    // match n { 1 => { a = 1 }, 2 => { a = 2 }, _ => { a = 0 } }
    let scrutinee = ident("n");
    let mk_arm = |val: i64, body_val: i64| MatchArm {
        pattern: MatchPattern {
            kind: MatchPatternKind::Literal(Expr {
                kind: ExprKind::Int(val),
                span: span(),
            }),
            span: span(),
        },
        body: Expr {
            kind: ExprKind::Lambda {
                params: vec![],
                body: Box::new(Block {
                    params: vec![],
                    items: vec![assign("a", int(body_val))],
                    span: span(),
                }),
            },
            span: span(),
        },
        span: span(),
    };
    let arms = vec![mk_arm(1, 1), mk_arm(2, 2)];
    let match_expr = Expr {
        kind: ExprKind::Match {
            scrutinee: Box::new(scrutinee),
            arms,
        },
        span: span(),
    };
    let body = Block {
        params: vec![],
        items: vec![BlockItem::Expr(match_expr)],
        span: span(),
    };
    let scope: SignalScope = vec![
        ("n".to_owned(), SignalId::from(1u32)),
        ("a".to_owned(), SignalId::from(2u32)),
    ];
    let result = compile_handler_with_params(
        &body,
        &[],
        &scope,
        &HashSet::new(),
        HandlerCtx {
            metadata: &IrMetadata {
                field_indices: &HashMap::new(),
                expr_types: &HashMap::new(),
            },
            prop_indices: &mut std::collections::HashMap::new(),
            span: span(),
            str_interner: &mut |_s| StringTable::new().intern(_s),
        },
    );
    let (code, _) = result.expect("match with literal arms must compile");
    // Must contain EQ_I64 (value comparison) in addition to MATCH_TAG.
    assert!(
        code.contains(&raw::EQ_I64),
        "literal match arms must emit EQ_I64 for value comparison: {code:?}"
    );
    assert!(
        code.contains(&raw::MATCH_TAG),
        "literal match arms must emit MATCH_TAG for type gate: {code:?}"
    );
}
