//! Binding and match pattern printing.
//!
//! Covers the three pattern spaces the printer re-emits: binding patterns in
//! `ForEach`/lambda parameters ([`write_pattern`]), `let` destructuring
//! ([`write_let_pattern`]), and `match` arms ([`write_match_pattern`]).

use crate::ast::{Expr, LetPattern, MatchPattern, MatchPatternKind, Pattern};

/// Appends a `let` binding (`let pattern = value`); the value is omitted when
/// the parser produced a declaration-only binding.
pub(crate) fn write_let(
    out: &mut String,
    pattern: &LetPattern,
    value: Option<&Expr>,
    indent: usize,
) {
    out.push_str("let ");
    write_let_pattern(out, pattern);
    if let Some(value) = value {
        out.push_str(" = ");
        super::write_expr(out, value, indent);
    }
}

/// Appends a binding pattern (`item`, `*`, `a, b`).
pub(crate) fn write_pattern(out: &mut String, pattern: &Pattern) {
    match pattern {
        Pattern::Ident(ident) => out.push_str(&ident.name),
        Pattern::Wildcard(_) => out.push('_'),
    }
}

/// Appends a `let`-binding pattern (`x`, `(a, b)`, `{a, b}`).
fn write_let_pattern(out: &mut String, pattern: &LetPattern) {
    match pattern {
        LetPattern::Ident(ident) => out.push_str(&ident.name),
        LetPattern::Tuple(parts) => {
            out.push('(');
            for (index, part) in parts.iter().enumerate() {
                if index > 0 {
                    out.push_str(", ");
                }
                write_let_pattern(out, part);
            }
            out.push(')');
        }
        LetPattern::Record(idents) => {
            out.push('{');
            for (index, ident) in idents.iter().enumerate() {
                if index > 0 {
                    out.push_str(", ");
                }
                out.push_str(&ident.name);
            }
            out.push('}');
        }
    }
}

/// Appends a `match` arm pattern (`*`, `Circle(r)`, `0`, `n if n > 0`).
pub(crate) fn write_match_pattern(out: &mut String, pattern: &MatchPattern) {
    match &pattern.kind {
        MatchPatternKind::Wildcard => out.push('_'),
        MatchPatternKind::Literal(expr) => super::write_expr(out, expr, 0),
        MatchPatternKind::Variant { name, fields } => {
            out.push_str(&name.name);
            if !fields.is_empty() {
                out.push('(');
                for (index, field) in fields.iter().enumerate() {
                    if index > 0 {
                        out.push_str(", ");
                    }
                    write_pattern(out, field);
                }
                out.push(')');
            }
        }
        MatchPatternKind::Guard { name, cond } => {
            out.push_str(&name.name);
            out.push_str(" if ");
            super::write_expr(out, cond, 0);
        }
    }
}
