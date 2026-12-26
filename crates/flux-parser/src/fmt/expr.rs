//! Pretty-printing for [`crate::ast::Expr`] and [`crate::ast::Block`].
//!
//! This is the heart of `flux fmt`: it re-emits expressions from the parsed AST
//! in the canonical indentation-delimited "dream" surface (ADR-0029). Because
//! the parser special-cases two block shapes — the code block (child views) and
//! the prop block (`Image(url) { width: size }`) — the printer mirrors that
//! distinction exactly so that `parse(print(parse(src)))` is stable.
//!
//! Operator precedence is preserved with explicit parentheses where the
//! surrounding context would otherwise re-associate a sub-expression.
//!
//! The printer is split into single-responsibility family modules (FLUX-088),
//! all reachable through this facade:
//!
//! * [`literal`] — scalars, lists, records, string/float canonicalization;
//! * [`operator`] — binary-operator spelling, precedence, parenthesization;
//! * [`access`] — field access, optional chaining, assignment;
//! * [`pattern`] — binding patterns, `let` destructuring, `match` arms;
//! * [`block`] — code blocks, prop blocks, indented declaration bodies;
//! * [`call`] — argument lists, view calls, lambdas, `ForEach`;
//! * [`control`] — `if`/`when`/`match`, `provide`, lifecycle blocks,
//!   `resource`/`await`/`createRef`.

mod access;
mod block;
mod call;
mod control;
mod literal;
mod operator;
mod pattern;

pub(crate) use block::{write_block, write_indented_block};

use crate::ast::{Expr, ExprKind, FnName};

/// Appends a function/method name, quoting operator names as written.
pub(crate) fn write_fn_name(out: &mut String, name: &FnName) {
    out.push_str(&name.text);
}

/// Appends `expr` at `indent` levels, wrapping it in parentheses whenever its
/// precedence is lower than the base precedence so the parse round-trips
/// unchanged.
pub(crate) fn write_expr(out: &mut String, expr: &Expr, indent: usize) {
    write_expr_prec(out, expr, indent, operator::PREC_BASE);
}

/// Like [`write_expr`] but honours binary-operator precedence: each family
/// module prints exactly one `ExprKind` shape, so the dispatcher below is the
/// single place that maps a variant to its printer.
fn write_expr_prec(out: &mut String, expr: &Expr, indent: usize, parent_prec: u8) {
    match &expr.kind {
        ExprKind::Int(value) => literal::write_int(out, *value),
        ExprKind::Float(value) => literal::write_float(out, *value),
        ExprKind::Bool(value) => literal::write_bool(out, *value),
        ExprKind::Null => literal::write_null(out),
        ExprKind::Elided => literal::write_elided(out),
        ExprKind::Str(parts) => literal::write_string(out, parts),
        ExprKind::Ident(name) => literal::write_ident(out, name),
        ExprKind::List(items) => literal::write_list(out, items, indent),
        ExprKind::Record { name, fields } => literal::write_record(out, name, fields, indent),
        ExprKind::Binary { op, lhs, rhs } => {
            operator::write_binary(out, *op, lhs, rhs, indent, parent_prec);
        }
        ExprKind::Field { base, field } => access::write_field(out, base, field, indent),
        ExprKind::OptField { base, field } => access::write_opt_field(out, base, field, indent),
        ExprKind::Call {
            callee,
            args,
            trailing,
        } => call::write_call(out, callee, args, trailing.as_deref(), indent),
        ExprKind::Let { pattern, value } => {
            pattern::write_let(out, pattern, value.as_deref(), indent);
        }
        ExprKind::Assign { target, value } => access::write_assign(out, target, value, indent),
        ExprKind::If {
            cond,
            then_block,
            else_branch,
        } => control::write_if(out, cond, then_block, else_branch.as_deref(), indent),
        ExprKind::When {
            cond,
            then_block,
            otherwise,
        } => control::write_when(out, cond, then_block, otherwise.as_deref(), indent),
        ExprKind::Match { scrutinee, arms } => control::write_match(out, scrutinee, arms, indent),
        ExprKind::ForEach { items, key, body } => {
            call::write_for_each(out, items, key, body, indent);
        }
        ExprKind::Provide { context, value } => {
            control::write_provide(out, context, value, indent);
        }
        ExprKind::UseContext(name) => control::write_use_context(out, name),
        ExprKind::Lambda { params, body } => call::write_lambda(out, params, body, indent),
        ExprKind::Lifecycle { kind, body } => {
            control::write_lifecycle(out, *kind, body, indent);
        }
        ExprKind::Resource(inner) => control::write_resource(out, inner),
        ExprKind::Await(inner) => control::write_await(out, inner, indent),
        ExprKind::CreateRef { args } => control::write_create_ref(out, args),
    }
}
