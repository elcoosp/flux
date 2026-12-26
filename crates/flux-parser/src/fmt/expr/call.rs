//! Call-shape printing: argument lists, view calls with trailing blocks,
//! lambdas, and `ForEach` bodies.
//!
//! A `Call` node keeps its parentheses even when argument-less (`Home()`),
//! because the parser reads a bare `Home` ident as a different node kind —
//! the printer must not collapse it.

use crate::ast::{Arg, Block, Expr, Param};

/// Appends a closing `)`-delimited argument list (call or annotation args).
fn write_args(out: &mut String, args: &[Arg], indent: usize) {
    out.push('(');
    for (index, arg) in args.iter().enumerate() {
        if index > 0 {
            out.push_str(", ");
        }
        match arg {
            Arg::Positional(expr) => super::write_expr(out, expr, indent),
            Arg::Named { name, value } => {
                out.push_str(&name.name);
                out.push_str(": ");
                super::write_expr(out, value, indent);
            }
        }
    }
    out.push(')');
}

/// Appends a lambda parameter list (`a, b`), with no surrounding delimiters.
fn write_lambda_params(out: &mut String, params: &[Param]) {
    for (index, param) in params.iter().enumerate() {
        if index > 0 {
            out.push_str(", ");
        }
        out.push_str(&param.name.name);
        if let Some(ty) = &param.ty {
            out.push_str(": ");
            crate::fmt::ty::write_type(out, ty);
        }
    }
}

/// Appends a call: `callee(args)` with its optional trailing block. The
/// argument-less + block-less shape prints `()` so the re-parse stays a
/// `Call` instead of collapsing to a bare `Ident`.
pub(crate) fn write_call(
    out: &mut String,
    callee: &Expr,
    args: &[Arg],
    trailing: Option<&Block>,
    indent: usize,
) {
    super::write_expr(out, callee, indent);
    match (args.is_empty(), trailing.is_some()) {
        (true, false) => out.push_str("()"),
        // A view call with children but no arguments: `Column { … }`.
        (true, true) => {
            if let Some(block) = trailing {
                super::block::write_block(out, block, indent, false);
            }
        }
        // A call with arguments: `Button(text: "x")`, optionally with a
        // trailing block.
        (false, _) => {
            write_args(out, args, indent);
            if let Some(block) = trailing {
                super::block::write_block(out, block, indent, false);
            }
        }
    }
}

/// Appends a `ForEach(items, key: …)` with its `binding =>` body block.
pub(crate) fn write_for_each(
    out: &mut String,
    items: &Expr,
    key: &Expr,
    body: &Block,
    indent: usize,
) {
    out.push_str("ForEach(");
    super::write_expr(out, items, 0);
    out.push_str(", key: ");
    super::write_expr(out, key, 0);
    out.push(')');
    super::block::write_block(out, body, indent, true);
}

/// Appends a lambda (`|| body` / `|a, b| body`).
pub(crate) fn write_lambda(out: &mut String, params: &[Param], body: &Block, indent: usize) {
    if params.is_empty() {
        out.push_str("||");
    } else {
        out.push('|');
        write_lambda_params(out, params);
        out.push('|');
    }
    super::block::write_block(out, body, indent, false);
}
