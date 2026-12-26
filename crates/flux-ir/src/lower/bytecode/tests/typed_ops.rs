//! Typed opcode selection tests (T-103): the opcode family is chosen from the
//! type checker's inferred `TypeKind`, not a syntactic heuristic.

use std::collections::HashMap;

use flux_parser::{BinOp, Block, BlockItem, Expr, ExprKind};
use flux_syntax::StringTable;
use flux_syntax::TypeKind;
use flux_syntax::opcode::raw;

use crate::lower::ids::{ExprNodeKind, expr_node_id};

use super::helpers::{count_scope, ident, int, span};
use crate::lower::bytecode::{IrMetadata, compile_handler};

#[test]
fn typed_opcode_selection_float_add_emits_add_f64() {
    // `count + 1.0` where count: Float → ADD_F64, never ADD_I64.
    // This verifies T-103: the opcode family is chosen from the type
    // checker's inferred TypeKind, not a syntactic heuristic.
    let lhs = ident("count");
    let mut expr_types = HashMap::new();
    expr_types.insert(expr_node_id(&lhs, ExprNodeKind::Primitive), TypeKind::Float);

    let body = Block {
        params: vec![],
        items: vec![BlockItem::Expr(Expr {
            kind: ExprKind::Binary {
                op: BinOp::Add,
                lhs: Box::new(lhs),
                rhs: Box::new(Expr {
                    kind: ExprKind::Float(1.0),
                    span: span(),
                }),
            },
            span: span(),
        })],
        span: span(),
    };

    let (bytecode, _) = compile_handler(
        &body,
        &count_scope(),
        &std::collections::HashSet::new(),
        &IrMetadata {
            field_indices: &std::collections::HashMap::new(),
            expr_types: &expr_types,
        },
        &mut std::collections::HashMap::new(),
        span(),
        &mut |_s| StringTable::new().intern(_s),
    )
    .expect("compiles");

    assert!(
        bytecode.contains(&raw::ADD_F64),
        "expected ADD_F64 for Float operands: {bytecode:?}"
    );
    assert!(
        !bytecode.contains(&raw::ADD_I64),
        "ADD_I64 must not appear for Float operands: {bytecode:?}"
    );
}

#[test]
fn typed_opcode_selection_float_le_emits_gt_f64_plus_not_bool() {
    // `count <= 1.0` where count: Float → GT_F64 + NOT_BOOL.
    // Appendix E §E.2: the ISA has no LTE_F64, so `<=` is lowered to
    // `!(a > b)` via GT_F64 followed by NOT_BOOL.
    let lhs = ident("count");
    let mut expr_types = HashMap::new();
    expr_types.insert(expr_node_id(&lhs, ExprNodeKind::Primitive), TypeKind::Float);

    let body = Block {
        params: vec![],
        items: vec![BlockItem::Expr(Expr {
            kind: ExprKind::Binary {
                op: BinOp::Le,
                lhs: Box::new(lhs),
                rhs: Box::new(Expr {
                    kind: ExprKind::Float(1.0),
                    span: span(),
                }),
            },
            span: span(),
        })],
        span: span(),
    };

    let (bytecode, _) = compile_handler(
        &body,
        &count_scope(),
        &std::collections::HashSet::new(),
        &IrMetadata {
            field_indices: &std::collections::HashMap::new(),
            expr_types: &expr_types,
        },
        &mut std::collections::HashMap::new(),
        span(),
        &mut |_s| StringTable::new().intern(_s),
    )
    .expect("compiles");

    assert!(
        bytecode.contains(&raw::GT_F64),
        "expected GT_F64 for Float `<=`: {bytecode:?}"
    );
    assert!(
        bytecode.contains(&raw::NOT_BOOL),
        "expected NOT_BOOL to negate the GT_F64 result: {bytecode:?}"
    );
}

#[test]
fn typed_opcode_selection_string_add_emits_str_concat() {
    // `"a" + "b"` where lhs: String → STR_CONCAT, not ADD_I64 or ADD_F64.
    let lhs = Expr {
        kind: ExprKind::Str(vec![flux_parser::StrPart::Text("a".to_owned())]),
        span: span(),
    };
    let mut expr_types = HashMap::new();
    expr_types.insert(
        expr_node_id(&lhs, ExprNodeKind::Primitive),
        TypeKind::String,
    );

    let body = Block {
        params: vec![],
        items: vec![BlockItem::Expr(Expr {
            kind: ExprKind::Binary {
                op: BinOp::Add,
                lhs: Box::new(lhs),
                rhs: Box::new(Expr {
                    kind: ExprKind::Str(vec![flux_parser::StrPart::Text("b".to_owned())]),
                    span: span(),
                }),
            },
            span: span(),
        })],
        span: span(),
    };

    let (bytecode, _) = compile_handler(
        &body,
        &count_scope(),
        &std::collections::HashSet::new(),
        &IrMetadata {
            field_indices: &std::collections::HashMap::new(),
            expr_types: &expr_types,
        },
        &mut std::collections::HashMap::new(),
        span(),
        &mut |_s| StringTable::new().intern(_s),
    )
    .expect("compiles");

    assert!(
        bytecode.contains(&raw::STR_CONCAT),
        "expected STR_CONCAT for String operands: {bytecode:?}"
    );
    assert!(
        !bytecode.contains(&raw::ADD_I64),
        "ADD_I64 must not appear for String operands: {bytecode:?}"
    );
    assert!(
        !bytecode.contains(&raw::ADD_F64),
        "ADD_F64 must not appear for String operands: {bytecode:?}"
    );
}

#[test]
fn typed_opcode_selection_unknown_falls_back_to_int() {
    // Without type info (empty expr_types map), `count + 1` falls back
    // to ADD_I64 — preserves backward compatibility for untyped call sites.
    let body = Block {
        params: vec![],
        items: vec![BlockItem::Expr(Expr {
            kind: ExprKind::Binary {
                op: BinOp::Add,
                lhs: Box::new(ident("count")),
                rhs: Box::new(int(1)),
            },
            span: span(),
        })],
        span: span(),
    };

    let (bytecode, _) = compile_handler(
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
        bytecode.contains(&raw::ADD_I64),
        "expected ADD_I64 fallback when type is absent: {bytecode:?}"
    );
}
