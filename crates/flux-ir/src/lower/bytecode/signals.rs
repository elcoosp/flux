//! Signal-dependency walk: the thunk-less fallback source of a node's
//! `signal_deps` (T13), plus the shared empty constructor set for emitters
//! that never resolve calls.

use std::collections::HashSet;

use flux_parser::{Expr, ExprKind};
use flux_syntax::SignalId;

use super::context::SignalScope;

/// Walks `exprs`, collecting the distinct `READ_SIGNAL` ids that appear as
/// signal references (identifiers resolving to a signal in `scope`).
///
/// This is the fallback source of a node's `signal_deps` (T13) for nodes whose
/// prop/control expressions cannot be compiled into a thunk (see
/// [`compile_prop_thunk`]). It never errors and never allocates registers.
#[must_use]
pub(crate) fn collect_read_signals(exprs: &[&Expr], scope: &SignalScope) -> Vec<SignalId> {
    let mut found: Vec<SignalId> = Vec::new();
    for expr in exprs {
        collect_in_expr(expr, scope, &mut found);
    }
    found.sort_unstable();
    found.dedup();
    found
}

/// Recursively gathers signal ids referenced by name in `expr`.
pub(super) fn collect_in_expr(expr: &Expr, scope: &SignalScope, found: &mut Vec<SignalId>) {
    match &expr.kind {
        ExprKind::Ident(ident) => {
            if let Some((_, id)) = scope.iter().find(|(n, _)| n == &ident.name) {
                if !found.contains(id) {
                    found.push(*id);
                }
            }
        }
        ExprKind::Binary { lhs, rhs, .. } => {
            collect_in_expr(lhs, scope, found);
            collect_in_expr(rhs, scope, found);
        }
        ExprKind::If {
            cond,
            then_block,
            else_branch,
        } => {
            collect_in_expr(cond, scope, found);
            collect_in_block(then_block, scope, found);
            if let Some(other) = else_branch {
                collect_in_expr(other, scope, found);
            }
        }
        ExprKind::When {
            cond,
            then_block,
            otherwise,
        } => {
            collect_in_expr(cond, scope, found);
            collect_in_block(then_block, scope, found);
            if let Some(block) = otherwise {
                collect_in_block(block, scope, found);
            }
        }
        ExprKind::Match { scrutinee, arms } => {
            collect_in_expr(scrutinee, scope, found);
            for arm in arms {
                collect_in_expr(&arm.body, scope, found);
            }
        }
        ExprKind::Call {
            args,
            trailing,
            callee,
        } => {
            collect_in_expr(callee, scope, found);
            for arg in args {
                collect_in_expr(arg.value(), scope, found);
            }
            if let Some(block) = trailing {
                collect_in_block(block, scope, found);
            }
        }
        ExprKind::Record { fields, .. } => {
            for (_, field_expr) in fields {
                collect_in_expr(field_expr, scope, found);
            }
        }
        ExprKind::List(items) => {
            for item in items {
                collect_in_expr(item, scope, found);
            }
        }
        ExprKind::Field { base, .. } => collect_in_expr(base, scope, found),
        ExprKind::Let { value: Some(v), .. } => collect_in_expr(v, scope, found),
        ExprKind::Assign { value, .. } => collect_in_expr(value, scope, found),
        ExprKind::Await(inner) => collect_in_expr(inner, scope, found),
        _ => {}
    }
}

/// Collects signal references inside a block body.
pub(super) fn collect_in_block(
    block: &flux_parser::Block,
    scope: &SignalScope,
    found: &mut Vec<SignalId>,
) {
    for item in &block.items {
        match item {
            flux_parser::BlockItem::Expr(expr) => collect_in_expr(expr, scope, found),
            flux_parser::BlockItem::State(decl) => collect_in_expr(&decl.init, scope, found),
            _ => {}
        }
    }
}

/// A shared, empty constructor set for emitters that never resolve calls
/// (prop thunks). `compile_handler` always passes the real set from `TypedAST`.
pub(super) fn empty_constructors() -> &'static HashSet<String> {
    static EMPTY: std::sync::LazyLock<HashSet<String>> = std::sync::LazyLock::new(HashSet::new);
    &EMPTY
}
