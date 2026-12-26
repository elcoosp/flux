//! Canonical expression rendering for the structural view tree.
//!
//! The release walk renders conditions, collections, keys, and pattern labels
//! to backend-agnostic strings so Swift `\(x)` and Kotlin `${x}` compare equal.
//! Every renderer here mirrors its `flux_parity::bridge` counterpart exactly —
//! a spelling difference would produce a false JSON parity divergence.

use flux_parser::{BinOp, Expr, ExprKind, StrPart};

/// Renders an expression to a canonical, backend-agnostic string so Swift
/// `\(x)` and Kotlin `${x}` compare equal. Mirrors `flux_parity::bridge::canonicalize_expr`.
pub(super) fn canonicalize_expr(text: &str) -> String {
    // Audit fix (cross-cutting theme #1): the previous version checked
    // `contains("unsupported")` BEFORE the string-literal branch, so a
    // user-authored literal containing the word "unsupported" (e.g.
    // `Text("unsupported feature")`) canonicalized to `0` on the codegen
    // side while parity kept the literal — a false divergence for any app
    // that mentioned the word. Match `flux_parity::bridge::canonicalize_expr`
    // exactly: string-literal handling first, key-path normalization second,
    // placeholder collapse last.
    let t = text.trim();
    if t.starts_with('"') && t.ends_with('"') && t.len() >= 2 {
        // String literal: normalize interpolation delimiters to `{…}`.
        let inner = &t[1..t.len() - 1];
        let inner = inner.replace("\\(", "{").replace("${", "{");
        return format!("\"{inner}\"");
    }
    // Key paths: `\.self` / `\.id` (Swift) and `{ it }` / `{ it.id }` (Kotlin).
    let t = t
        .replace("\\.self", "key:.self")
        .replace("\\.id", "key:.id");
    let t = t
        .replace("{ it }", "key:.self")
        .replace("{ it.id }", "key:.id");
    // Collapse any spelling of the "unsupported expression" placeholder to a
    // canonical `0` so the dev-path and release-path reduced trees compare
    // equal under JSON parity.
    let lowered = t.to_ascii_lowercase();
    if lowered.contains("unsupported") {
        return "0".to_owned();
    }
    t
}

/// Renders a condition in canonical form.
pub(super) fn render_cond(cond: &Expr) -> String {
    canonicalize_expr(&render_expr(cond))
}

/// Renders a `ForEach` key extractor to canonical form, matching the dev-path
/// [`flux_parity::bridge::render_key`] so the two reduced trees compare equal.
/// A key lambda `fn(u){u.id}` → `key:.id`; `fn(u){u}` → `key:.self`.
pub(super) fn render_key(key: &Expr) -> String {
    if let ExprKind::Lambda { params, body } = &key.kind {
        if let Some(param) = params.first() {
            if let Some(flux_parser::BlockItem::Expr(inner)) = body.items.first() {
                if let ExprKind::Field { base, field } = &inner.kind {
                    if let ExprKind::Ident(base_id) = &base.kind {
                        if base_id.name == param.name.name {
                            return format!("key:.{}", field.name);
                        }
                    }
                }
            }
        }
    }
    "key:.self".to_owned()
}

/// Backend-agnostic expression renderer, kept identical to the dev-path
/// [`flux_parity::bridge::render_expr`] so the two reduced trees canonicalize to
/// the same strings and JSON parity holds.
pub(super) fn render_expr(expr: &Expr) -> String {
    match &expr.kind {
        ExprKind::Int(value) => value.to_string(),
        ExprKind::Float(value) => render_float(*value),
        ExprKind::Bool(value) => value.to_string(),
        ExprKind::Str(parts) => render_string(parts),
        ExprKind::Ident(ident) => ident.name.clone(),
        ExprKind::Binary { op, lhs, rhs, .. } => {
            format!(
                "({} {} {})",
                render_expr(lhs),
                binop_symbol(*op),
                render_expr(rhs)
            )
        }
        ExprKind::Field { base, field, .. } => {
            format!("{}.{}", render_expr(base), field.name)
        }
        ExprKind::List(items) => {
            let rendered: Vec<String> = items.iter().map(render_expr).collect();
            format!("[{}]", rendered.join(", "))
        }
        _ => "/* unsupported expr */ 0".to_owned(),
    }
}

fn render_float(value: f64) -> String {
    if value.fract() == 0.0 {
        format!("{value:.1}")
    } else {
        value.to_string()
    }
}

fn render_string(parts: &[StrPart]) -> String {
    let mut body = String::new();
    for part in parts {
        match part {
            StrPart::Text(text) => body.push_str(text),
            StrPart::Interp(expr) => {
                body.push('{');
                body.push_str(&render_expr(expr));
                body.push('}');
            }
            _ => {}
        }
    }
    format!("\"{body}\"")
}

fn binop_symbol(op: BinOp) -> &'static str {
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
        _ => "<unknown-binop>", // Mirrors flux-parity; see audit theme #1.
    }
}
