//! Scalar, collection, and string-literal printing for [`crate::ast::Expr`].
//!
//! These are the leaf forms of the expression printer: they never recurse
//! into block layout except for the two collection shapes (`[a, b, c]` and
//! `Name { field: value }` records), whose field expressions are printed
//! inline at the same indent.

use std::fmt::Write;

use crate::ast::{Expr, Ident, StrPart};

/// Appends an integer literal.
pub(crate) fn write_int(out: &mut String, value: i64) {
    let _ = write!(out, "{value}");
}

/// Appends a boolean literal (`true` / `false`).
pub(crate) fn write_bool(out: &mut String, value: bool) {
    out.push_str(if value { "true" } else { "false" });
}

/// Appends the `Null` literal.
pub(crate) fn write_null(out: &mut String) {
    out.push_str("Null");
}

/// Appends the `...` elided-argument marker.
pub(crate) fn write_elided(out: &mut String) {
    out.push_str("...");
}

/// Appends an identifier. An empty-name ident only appears for anonymous
/// record literals; never print it standalone.
pub(crate) fn write_ident(out: &mut String, ident: &Ident) {
    if ident.name.is_empty() {
        return;
    }
    out.push_str(&ident.name);
}

/// Appends a float literal canonically: always with a decimal point, normalized
/// via `format!("{val:.6?}")` is avoided — we re-render with sufficient
/// precision and trim trailing zeros so `0.5` and `0.500000` both print `0.5`.
pub(crate) fn write_float(out: &mut String, val: f64) {
    if val.is_nan() {
        out.push_str("NaN");
        return;
    }
    if val.is_infinite() {
        if val < 0.0 {
            out.push_str("-inf");
        } else {
            out.push_str("inf");
        }
        return;
    }
    // Render with full round-trip precision, then ensure a decimal point so the
    // lexer classifies it as a float and not an int.
    let mut rendered = format!("{val:.15}");
    // Trim trailing zeros after the decimal point.
    if let Some(dot) = rendered.find('.') {
        let trimmed = rendered.trim_end_matches('0');
        if trimmed.ends_with('.') {
            rendered.truncate(dot + 2); // keep one trailing zero: `1.0`
        } else {
            rendered = trimmed.to_owned();
        }
    }
    if !rendered.contains('.') {
        // Whole number: the lexer needs a decimal to read a float.
        let _ = write!(out, "{val:.1}");
        return;
    }
    out.push_str(&rendered);
}

/// Appends a string literal, re-escaping its pieces canonically.
pub(crate) fn write_string(out: &mut String, parts: &[StrPart]) {
    out.push('"');
    for part in parts {
        match part {
            StrPart::Text(text) => {
                for ch in text.chars() {
                    match ch {
                        '"' => out.push_str("\\\""),
                        '\\' => out.push_str("\\\\"),
                        '\n' => out.push_str("\\n"),
                        '\t' => out.push_str("\\t"),
                        '\r' => out.push_str("\\r"),
                        // Re-escape braces so interpolated strings round-trip:
                        // the parser reads `\{` / `\}` as literal braces in text
                        // (push_escape), so the formatter must emit the escapes.
                        '{' => out.push_str("\\{"),
                        '}' => out.push_str("\\}"),
                        other => out.push(other),
                    }
                }
            }
            StrPart::Interp(expr) => {
                out.push('{');
                super::write_expr(out, expr, 0);
                out.push('}');
            }
        }
    }
    out.push('"');
}

/// Appends a list literal (`[a, b, c]`) with its items inline.
pub(crate) fn write_list(out: &mut String, items: &[Expr], indent: usize) {
    out.push('[');
    for (index, item) in items.iter().enumerate() {
        if index > 0 {
            out.push_str(", ");
        }
        super::write_expr(out, item, indent);
    }
    out.push(']');
}

/// Appends a record literal. A named record prints its type name first
/// (`Font { family: "" }`); an anonymous record (empty-name ident) prints the
/// braces alone.
pub(crate) fn write_record(
    out: &mut String,
    name: &Ident,
    fields: &[(Ident, Expr)],
    indent: usize,
) {
    if !name.name.is_empty() {
        out.push_str(&name.name);
        out.push(' ');
    }
    out.push_str("{ ");
    for (index, (field, value)) in fields.iter().enumerate() {
        if index > 0 {
            out.push_str(", ");
        }
        out.push_str(&field.name);
        out.push_str(": ");
        super::write_expr(out, value, indent);
    }
    out.push_str(" }");
}
