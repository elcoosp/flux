//! Component-declaration logic for the Kotlin backend: the component header/footer forms, state cells, record/sum type declarations, and the `emit_match` renderer.

use crate::backend_impl::Kotlin;
use flux_codegen_core::backend::Backend;
use flux_codegen_core::emitter::Emitter;
use flux_codegen_core::model::{ComponentMeta, native_type};
use flux_parser::TypeDecl;
use std::collections::HashMap;

pub(crate) fn emit_component_header(
    em: &mut Emitter<'_, Kotlin>,
    name: &str,
    generics: &str,
    meta: &ComponentMeta<'_>,
    subst: &HashMap<String, String>,
) {
    // Audit T-403.4: parameters separated by ", " (not leading commas).
    let params: Vec<String> = meta
        .props()
        .iter()
        .map(|prop| {
            let ty = native_type::<Kotlin>(&prop.ty, subst);
            format!("{}: {}", prop.name.name, ty)
        })
        .collect();
    // Round-16: Kotlin places a function's type-parameter clause **before**
    // the function name (`fun <T> ListView(...)`), unlike Swift where it
    // follows the type name (`struct ListView<T>`). The trait passes
    // `generics` as the Swift-style `<T: Bound>` suffix, so Kotlin must
    // reorder. `generic_clause` in `model.rs` produces the same `<T: Bound>`
    // spelling that Kotlin accepts, only in a different position.
    let header = if params.is_empty() {
        format!("@Composable fun {generics}{name}(\n) {{")
    } else {
        format!(
            "@Composable fun {generics}{name}(\n     {}\n) {{",
            params.join("\n     ")
        )
    };
    em.append_line(&header);
}

pub(crate) fn emit_state_cell(
    em: &mut Emitter<'_, Kotlin>,
    name: &str,
    ty: &str,
    init: &str,
    _subst: &HashMap<String, String>,
    _router_start: Option<&str>,
) {
    em.append_line(&format!(
        "    var {name} by remember {{ mutableStateOf<{ty}>({init}) }}"
    ));
}

pub(crate) fn emit_sum_type(em: &mut Emitter<'_, Kotlin>, sum: &TypeDecl) {
    let name = &sum.name.name;
    em.append_line(&format!("sealed interface {name}"));
    for variant in &sum.variants {
        let vname = &variant.name.name;
        if variant.fields.is_empty() {
            em.append_line(&format!("    data object {vname} : {name}"));
        } else {
            let params: Vec<String> = variant
                .fields
                .iter()
                .enumerate()
                .map(|(i, t)| {
                    format!(
                        "val field{i}: {}",
                        native_type::<Kotlin>(t, &HashMap::new())
                    )
                })
                .collect();
            em.append_line(&format!(
                "    data class {vname}({}) : {name}",
                params.join(", ")
            ));
        }
    }
}

pub(crate) fn emit_match(em: &mut Emitter<'_, Kotlin>, id: flux_syntax::NodeId, indent: usize) {
    // Resolve the match expression up front (borrowing `em` immutably), then
    // release the borrow before we start emitting (which mutates `em`).
    let Some((subject, arms)) = em.lookup_expr(id).and_then(|expr| {
        if let flux_parser::ExprKind::Match { scrutinee, arms } = &expr.kind {
            Some((em.render(scrutinee), arms.clone()))
        } else {
            None
        }
    }) else {
        return;
    };
    em.line(indent, &format!("when ({subject}) {{"));
    let step = Kotlin::CHILD_STEP;
    for arm in &arms {
        match &arm.pattern.kind {
            flux_parser::MatchPatternKind::Wildcard => {
                em.line(indent + step, "else ->");
                em.emit_expr_body(&arm.body, indent + 2 * step);
            }
            flux_parser::MatchPatternKind::Variant { name, fields } => {
                // Round-16: Kotlin `when` arms accept either a single
                // expression or a `{ … }` block after `->`. When the
                // pattern binds fields, we emit `val r = shape.field0`
                // statements, which are NOT expressions — so the arm must
                // be wrapped in a block. The previous version emitted the
                // bare `val …` on the line after `->`, which is a Kotlin
                // syntax error (`Expecting an expression`). The Swift
                // backend sidesteps this because it binds fields inline
                // (`case .circle(let r):`); Kotlin cannot.
                let has_bindings = fields
                    .iter()
                    .any(|f| matches!(f, flux_parser::Pattern::Ident(_)));
                if !has_bindings {
                    em.line(indent + step, &format!("is {} ->", name.name));
                    em.emit_expr_body(&arm.body, indent + 2 * step);
                } else {
                    em.line(indent + step, &format!("is {} -> {{", name.name));
                    for (i, field) in fields.iter().enumerate() {
                        if let flux_parser::Pattern::Ident(bind) = field {
                            em.line(
                                indent + 2 * step,
                                &format!("val {} = {}.field{i}", bind.name, subject),
                            );
                        }
                    }
                    em.emit_expr_body(&arm.body, indent + 2 * step);
                    em.line(indent + step, "}");
                }
            }
            flux_parser::MatchPatternKind::Literal(lit) => {
                em.line(indent + step, &format!("{} ->", em.render(lit)));
                em.emit_expr_body(&arm.body, indent + 2 * step);
            }
            flux_parser::MatchPatternKind::Guard { name, .. } => {
                em.line(indent + step, &format!("is {} ->", name.name));
                em.emit_expr_body(&arm.body, indent + 2 * step);
            }
            _ => {
                em.line(indent + step, "else ->");
                em.emit_expr_body(&arm.body, indent + 2 * step);
            }
        }
    }
    em.line(indent, "}");
}
