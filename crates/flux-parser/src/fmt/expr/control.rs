//! Control-flow and reactive-form printing: `if`/`when`/`match`, `provide`,
//! `useContext`, lifecycle blocks (`onMount`/`onCleanup`/`effect`/`derived`/
//! `batch`/`untrack`), `resource`/`await`, and `createRef`.

use crate::ast::{Block, Expr, ExprKind, Ident, LifecycleKind, MatchArm, Type};

/// Returns the keyword spelling of a lifecycle form.
fn lifecycle_name(kind: LifecycleKind) -> &'static str {
    match kind {
        LifecycleKind::OnMount => "onMount",
        LifecycleKind::OnCleanup => "onCleanup",
        LifecycleKind::Effect => "effect",
        LifecycleKind::Derived => "derived",
        LifecycleKind::Batch => "batch",
        LifecycleKind::Untrack => "untrack",
    }
}

/// Appends `if cond { … } else …`, chaining `else if` and printing an `else`
/// lambda body as a block.
pub(crate) fn write_if(
    out: &mut String,
    cond: &Expr,
    then_block: &Block,
    else_branch: Option<&Expr>,
    indent: usize,
) {
    out.push_str("if ");
    super::write_expr(out, cond, indent);
    super::block::write_block(out, then_block, indent, false);
    if let Some(else_branch) = else_branch {
        out.push(' ');
        out.push_str("else ");
        match &else_branch.kind {
            // An `else if` chain falls through to the same `write_expr` printer
            // as any other expression so the chain stays flat instead of
            // nesting; an `else` lambda body prints as a block.
            ExprKind::Lambda { body, .. } => super::block::write_block(out, body, indent, false),
            _ => super::write_expr(out, else_branch, indent),
        }
    }
}

/// Appends `when cond { … } otherwise { … }`.
pub(crate) fn write_when(
    out: &mut String,
    cond: &Expr,
    then_block: &Block,
    otherwise: Option<&Block>,
    indent: usize,
) {
    out.push_str("when ");
    super::write_expr(out, cond, indent);
    super::block::write_block(out, then_block, indent, false);
    if let Some(otherwise) = otherwise {
        out.push(' ');
        out.push_str("otherwise");
        super::block::write_block(out, otherwise, indent, false);
    }
}

/// Appends a `match` expression with its arms, one per indented line.
pub(crate) fn write_match(out: &mut String, scrutinee: &Expr, arms: &[MatchArm], indent: usize) {
    out.push_str("match ");
    super::write_expr(out, scrutinee, indent);
    out.push_str(" {\n");
    let child = indent + 1;
    for arm in arms {
        out.push_str(&crate::fmt::indent_str(child));
        super::pattern::write_match_pattern(out, &arm.pattern);
        out.push_str(" => ");
        super::write_expr(out, &arm.body, child);
        out.push('\n');
    }
    out.push_str(&crate::fmt::indent_str(indent));
    out.push('}');
}

/// Appends `provide context with value`.
pub(crate) fn write_provide(out: &mut String, context: &Ident, value: &Expr, indent: usize) {
    out.push_str("provide ");
    out.push_str(&context.name);
    out.push_str(" with ");
    super::write_expr(out, value, indent);
}

/// Appends `useContext(Context)`.
pub(crate) fn write_use_context(out: &mut String, ident: &Ident) {
    out.push_str("useContext(");
    out.push_str(&ident.name);
    out.push(')');
}

/// Appends a lifecycle block (`onMount { … }`, `effect { … }`, …).
pub(crate) fn write_lifecycle(out: &mut String, kind: LifecycleKind, body: &Block, indent: usize) {
    out.push_str(lifecycle_name(kind));
    super::block::write_block(out, body, indent, false);
}

/// Appends `resource(inner)`. The inner expression prints at indent 0 (the
/// historical printer behavior — the block shape carries its own indent).
pub(crate) fn write_resource(out: &mut String, inner: &Expr) {
    out.push_str("resource(");
    super::write_expr(out, inner, 0);
    out.push(')');
}

/// Appends `await inner`.
pub(crate) fn write_await(out: &mut String, inner: &Expr, indent: usize) {
    out.push_str("await ");
    super::write_expr(out, inner, indent);
}

/// Appends `createRef[T, …]()` with its (usually empty) type-argument list.
pub(crate) fn write_create_ref(out: &mut String, args: &[Type]) {
    out.push_str("createRef");
    if !args.is_empty() {
        out.push('[');
        for (index, arg) in args.iter().enumerate() {
            if index > 0 {
                out.push_str(", ");
            }
            crate::fmt::ty::write_type(out, arg);
        }
        out.push(']');
    }
    out.push_str("()");
}
