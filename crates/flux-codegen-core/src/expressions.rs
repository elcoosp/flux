//! Rendering of Flux expressions to native expression text (shared, FLUX-047).
//!
//! The lowered arena drops runtime values to stay compact, so property values,
//! condition expressions and string interpolations are re-rendered from the
//! surface AST. The interpolation syntax differs per backend, so the
//! interpolation helper is parameterised by a [`flux_parser::StrPart`] walker
//! supplied by the [`Backend`]. Kotlin turns `{expr}`
//! into `${expr}`; Swift into `\(expr)`.
//!
//! This module is language-neutral: it builds the string body and asks the
//! backend for the placeholder fragment only where a construct cannot be
//! modelled as a plain value.

use flux_parser::{BinOp, Expr, ExprKind, StrPart};

use crate::backend::Backend;

/// Returns `true` when `callee` is the `RouterNav.navigate` call form.
///
/// `RouterNav.navigate(...)` parses as `Field { base: Ident("RouterNav"), field: "navigate" }`
/// — not as a single `Ident` with a dotted name — so we check the field-access shape.
fn is_router_navigate(callee: &Expr) -> bool {
    match &callee.kind {
        ExprKind::Field { base, field, .. } => {
            matches!(&base.kind, ExprKind::Ident(i) if i.name == "RouterNav")
                && field.name == "navigate"
        }
        // Also accept a dotted-ident form that some parser paths may produce.
        ExprKind::Ident(ident) => ident.name == "RouterNav.navigate",
        _ => false,
    }
}

/// Renders an `async fn` capability method call (FLUX-070) in the backend's
/// await form, or `None` when the callee is not an IDL-declared async method.
///
/// The sync/async binding comes from the capability IDL itself
/// ([`flux_types::CapabilityIdl::method_is_async`], ADR-0045 §3 — the same
/// table the dev-mode lowerer consults before emitting `AWAIT`), so the dev
/// bytecode and the release call site can never disagree about which
/// capability methods suspend. Arguments render through the shared expression
/// renderer; the emitted text carries `await`, which is the key the FLUX-064
/// handler wrap (`Task { }` / `GlobalScope.launch { }`) lifts on.
fn async_capability_call<B: Backend>(callee: &Expr, args: &[flux_parser::Arg]) -> Option<String> {
    let ExprKind::Field { base, field, .. } = &callee.kind else {
        return None;
    };
    let ExprKind::Ident(base_ident) = &base.kind else {
        return None;
    };
    if flux_types::CapabilityIdl::method_is_async(&base_ident.name, &field.name) != Some(true) {
        return None;
    }
    let rendered_args = args
        .iter()
        .map(|arg| render_expr::<B>(arg.value()))
        .collect::<Vec<_>>()
        .join(", ");
    let call = format!("{}.{}({rendered_args})", base_ident.name, field.name);
    Some(B::render_await(&call))
}

/// Renders `expr` as a native expression fragment.
#[must_use]
pub(crate) fn render_expr<B: Backend>(expr: &Expr) -> String {
    match &expr.kind {
        ExprKind::Int(value) => value.to_string(),
        ExprKind::Float(value) => render_float(*value),
        ExprKind::Bool(value) => value.to_string(),
        ExprKind::Str(parts) => render_string::<B>(parts),
        ExprKind::Ident(ident) => ident.name.clone(),
        ExprKind::Binary { op, lhs, rhs, .. } => render_binary::<B>(*op, lhs, rhs),
        ExprKind::Field { base, field, .. } => format!("{}.{}", render_expr::<B>(base), field.name),
        ExprKind::List(items) => render_list::<B>(items),
        _ => {
            // Calls, records, and other forms that the MLP does not model as a
            // plain value render as their source spelling in a comment so the
            // generated code still parses and is honest about the gap.
            B::unsupported_placeholder()
        }
    }
}

/// Renders a float without a trailing `.0` when it is integral.
#[must_use]
pub(crate) fn render_float(value: f64) -> String {
    if value.fract() == 0.0 {
        format!("{value:.1}")
    } else {
        value.to_string()
    }
}

/// Renders a string literal, translating `{expr}` interpolations into the
/// backend's interpolation syntax.
#[must_use]
pub fn render_string<B: Backend>(parts: &[StrPart]) -> String {
    let mut body = String::new();
    for part in parts {
        match part {
            StrPart::Text(text) => body.push_str(&B::escape_text(text)),
            StrPart::Interp(expr) => {
                body.push_str(B::interp_open());
                body.push_str(&render_expr::<B>(expr));
                body.push_str(B::interp_close());
            }
            // Audit fix: `StrPart` is `#[non_exhaustive]`. The previous wildcard
            // silently dropped the part — an empty string appeared where the
            // user wrote a value, invisible except as a runtime blank. Emit a
            // visible placeholder and `debug_assert!` so the gap is caught in
            // tests rather than shipped.
            _ => {
                debug_assert!(false, "render_string: unhandled StrPart variant");
                body.push_str("/* unhandled StrPart */");
            }
        }
    }
    format!("\"{body}\"")
}

/// Renders a binary operation with the native operator spelling (shared: the
/// operator set is identical across Kotlin and Swift).
#[must_use]
fn render_binary<B: Backend>(op: BinOp, lhs: &Expr, rhs: &Expr) -> String {
    let symbol = match op {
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
        // Audit fix: `BinOp` is `#[non_exhaustive]`; the previous `_ => "+"`
        // silently emitted the wrong operator for any future variant, giving
        // a wrong program with no diagnostic. Match the sentinel used by
        // `view_tree::binop_symbol` and `flux_parity::bridge::binop_symbol`
        // so all three drift-detectors converge: a visibly-broken token that
        // fails to compile rather than a plausible-but-wrong `+`.
        _ => "<unknown-binop>",
    };
    format!(
        "({} {} {})",
        render_expr::<B>(lhs),
        symbol,
        render_expr::<B>(rhs)
    )
}

/// Renders a list literal as a native collection expression.
#[must_use]
fn render_list<B: Backend>(items: &[Expr]) -> String {
    let rendered: Vec<String> = items.iter().map(render_expr::<B>).collect();
    B::list_literal(&rendered)
}

/// Renders one statement of a handler/lambda body.
#[must_use]
fn render_stmt<B: Backend>(stmt: &Expr) -> String {
    match &stmt.kind {
        ExprKind::Assign { target, value } => {
            format!("{} = {}", render_expr::<B>(target), render_expr::<B>(value))
        }
        ExprKind::Await(inner) => {
            // Audit T-403.8: backend-specific await rendering (Swift await vs Kotlin expr.await()).
            let rendered = render_expr::<B>(inner);
            B::render_await(&rendered)
        }
        ExprKind::Call { callee, args, .. } => {
            // `RouterNav.navigate("settings")` must become a native navigation
            // push in the release path. The dev VM writes the target to signal
            // 97 (routerActiveChildId); the release path pushes it via the
            // backend's navigation API.
            if is_router_navigate(callee) {
                if let Some(target) = args.first() {
                    let rendered = render_expr::<B>(target.value());
                    return B::router_navigate_expr(&rendered);
                }
            }
            // FLUX-070 / ADR-0045 §3: an `async fn` capability method's
            // release-path call site must be able to suspend. The backend's
            // await form (Swift `await …` / Kotlin `….await()`) reuses the
            // FLUX-064 handler wrap (`Task { }` / `GlobalScope.launch { }`)
            // keyed on the emitted `await`, exactly like an awaited
            // expression. Sync methods and callees outside the capability
            // IDL keep their existing renderings.
            if let Some(call) = async_capability_call::<B>(callee, args) {
                return call;
            }
            B::unsupported_placeholder()
        }
        _ => render_expr::<B>(stmt),
    }
}

/// Extracts the statement body of an `onClick`/`onTap` handler lambda and
/// renders it as a sequence of native statements. Returns `None` when the
/// handler is absent or empty, so callers can emit a bare `{ }` lambda.
#[must_use]
pub(crate) fn render_handler_body<B: Backend>(handler: &Expr) -> Option<String> {
    let ExprKind::Lambda { body, .. } = &handler.kind else {
        return None;
    };
    let mut out = String::new();
    for item in &body.items {
        if let flux_parser::BlockItem::Expr(stmt) = item {
            if !out.is_empty() {
                out.push('\n');
            }
            out.push_str(&render_stmt::<B>(stmt));
        }
    }
    if out.is_empty() { None } else { Some(out) }
}
