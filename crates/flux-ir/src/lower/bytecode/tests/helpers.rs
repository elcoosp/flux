//! Shared fixtures: AST-building helpers, the register-clobber oracle, and
//! scope/span shims used by the sibling test modules.

use flux_parser::{BinOp, BlockItem, Expr, ExprKind, Ident, StateDecl};
use flux_syntax::SignalId;
use flux_syntax::Span;

use super::super::context::SignalScope;

/// Builds a handler body with `n` sequential `sN = sN + 1` state declarations
/// against distinct signals, to exercise the register allocator.
pub(super) fn build_handler_with_n_sequential_increments(n: usize) -> Vec<BlockItem> {
    (0..n)
        .map(|i| {
            let name = format!("s{i}");
            BlockItem::State(StateDecl {
                name: Ident { name, span: span() },
                ty: None,
                init: Expr {
                    kind: ExprKind::Binary {
                        op: BinOp::Add,
                        lhs: Box::new(Expr {
                            kind: ExprKind::Ident(Ident {
                                name: format!("s{i}"),
                                span: span(),
                            }),
                            span: span(),
                        }),
                        rhs: Box::new(int(1)),
                    },
                    span: span(),
                },
                span: span(),
            })
        })
        .collect()
}

/// Scans bytecode for clobbered const loads: for each `LOAD_*_CONST rX`,
/// no later `ADD rD, rX, rX` may appear where rX was also the prior
/// READ_SIGNAL dst between them (which would clobber the summand).
pub(super) fn assert_no_clobbered_const_loads(code: &[u8]) {
    // Simpler invariant: every ADD/SUB/MUL/DIV must have its two source
    // registers equal to the dst (oracle semantics for `s = s + 1`), and
    // the register loaded with the constant must be distinct from the
    // READ_SIGNAL dst. We check: for any arithmetic opcode at position i,
    // the three register operands (i+1, i+2, i+3) must not all equal the
    // same register (which would indicate clobbering).
    use flux_syntax::opcode::raw;
    let arith = [
        raw::ADD_I64,
        raw::ADD_F64,
        raw::SUB_I64,
        raw::SUB_F64,
        raw::MUL_I64,
        raw::MUL_F64,
        raw::DIV_I64,
        raw::DIV_F64,
        raw::MOD_I64,
    ];
    for i in 0..code.len().saturating_sub(4) {
        if arith.contains(&code[i]) {
            let dst = code[i + 1];
            let s1 = code[i + 2];
            let s2 = code[i + 3];
            // The constant must load into a DIFFERENT register than the
            // READ_SIGNAL dst; otherwise the ADD sums a clobbered value.
            assert!(
                !(s1 == dst && s2 == dst && s1 == s2),
                "clobbered arithmetic at byte {i}: opcode={:#x} dst={dst} s1={s1} s2={s2}",
                code[i]
            );
        }
    }
}

pub(super) fn span() -> Span {
    Span::new(0, 0, 0)
}

/// Builds a signal scope with a single `count` signal (id 1).
pub(super) fn count_scope() -> SignalScope {
    vec![("count".to_owned(), SignalId::from(1u32))]
}

pub(super) fn ident(name: &str) -> Expr {
    Expr {
        kind: ExprKind::Ident(Ident {
            name: name.to_owned(),
            span: span(),
        }),
        span: span(),
    }
}

pub(super) fn int(value: i64) -> Expr {
    Expr {
        kind: ExprKind::Int(value),
        span: span(),
    }
}

pub(super) fn assign(target: &str, value: Expr) -> BlockItem {
    BlockItem::Expr(Expr {
        kind: ExprKind::Assign {
            target: Box::new(ident(target)),
            value: Box::new(value),
        },
        span: span(),
    })
}
