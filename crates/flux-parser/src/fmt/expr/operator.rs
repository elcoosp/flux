//! Binary-operator spelling, precedence, and the parenthesization rule for
//! [`crate::ast::Expr`] printing.
//!
//! The formatter preserves operator precedence with explicit parentheses
//! wherever the surrounding context would otherwise re-associate a
//! sub-expression (fmt/mod.rs canonical rules), so `parse(print(parse(src)))`
//! reproduces the original AST.

use crate::ast::{BinOp, Expr};

/// The minimum binary-operator precedence. Used as the base when no parent
/// operator constrains a sub-expression.
pub(crate) const PREC_BASE: u8 = 1;

/// Returns the textual spelling of a binary operator.
fn binop_spelling(op: BinOp) -> &'static str {
    match op {
        BinOp::Add => "+",
        BinOp::Sub => "-",
        BinOp::Mul => "*",
        BinOp::Div => "/",
        BinOp::Rem => "%",
        BinOp::Eq => "==",
        BinOp::Ne => "!=",
        BinOp::Lt => "<",
        BinOp::Gt => ">",
        BinOp::Le => "<=",
        BinOp::Ge => ">=",
        BinOp::And => "&&",
        BinOp::Or => "||",
    }
}

/// Returns the binding precedence of a binary operator (higher binds tighter).
fn binop_precedence(op: BinOp) -> u8 {
    match op {
        BinOp::Or => 1,
        BinOp::And => 2,
        BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Gt | BinOp::Le | BinOp::Ge => 3,
        BinOp::Add | BinOp::Sub => 4,
        BinOp::Mul | BinOp::Div | BinOp::Rem => 5,
    }
}

/// Appends a binary expression at `indent` levels, wrapping it in parentheses
/// whenever its precedence is lower than `parent_prec`. For left-associative
/// operators the right operand of the *same* precedence keeps its parens
/// (`a - (b - c)` ≠ `a - b - c`).
pub(crate) fn write_binary(
    out: &mut String,
    op: BinOp,
    lhs: &Expr,
    rhs: &Expr,
    indent: usize,
    parent_prec: u8,
) {
    let prec = binop_precedence(op);
    let needs_parens = parent_prec > prec;
    if needs_parens {
        out.push('(');
    }
    super::write_expr_prec(out, lhs, indent, prec);
    out.push(' ');
    out.push_str(binop_spelling(op));
    out.push(' ');
    super::write_expr_prec(out, rhs, indent, prec + 1);
    if needs_parens {
        out.push(')');
    }
}
