//! Field access, optional chaining, and assignment printing.
//!
//! These forms thread the printer through the receiver expression unchanged
//! (same indent, no extra parens): `a.b`, `a?.b`, and `target = value`.

use crate::ast::{Expr, Ident};

/// Appends `base.field`.
pub(crate) fn write_field(out: &mut String, base: &Expr, field: &Ident, indent: usize) {
    super::write_expr(out, base, indent);
    out.push('.');
    out.push_str(&field.name);
}

/// Appends `base?.field` (null-safe optional chaining, ADR-0051).
pub(crate) fn write_opt_field(out: &mut String, base: &Expr, field: &Ident, indent: usize) {
    super::write_expr(out, base, indent);
    out.push_str("?.");
    out.push_str(&field.name);
}

/// Appends `target = value`.
pub(crate) fn write_assign(out: &mut String, target: &Expr, value: &Expr, indent: usize) {
    super::write_expr(out, target, indent);
    out.push_str(" = ");
    super::write_expr(out, value, indent);
}
