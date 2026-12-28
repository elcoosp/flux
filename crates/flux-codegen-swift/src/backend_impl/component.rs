//! Component-declaration logic for the Swift backend: the component header/footer forms, state cells, record/sum type declarations, and the `emit_match` renderer.

use crate::backend_impl::Swift;
use flux_codegen_core::backend::{Backend, BackendText};
use flux_codegen_core::emitter::Emitter;
use flux_codegen_core::model::{ComponentMeta, native_type};
use flux_parser::TypeDecl;
use std::collections::HashMap;

pub(crate) fn emit_component_header(
    em: &mut Emitter<'_, Swift>,
    name: &str,
    generics: &str,
    meta: &ComponentMeta<'_>,
    subst: &HashMap<String, String>,
) {
    em.append_line(&format!("struct {name}{generics}: View {{"));
    for prop in meta.props() {
        let ty = native_type::<Swift>(&prop.ty, subst);
        em.append_line(&format!("    let {}: {ty}", prop.name.name));
    }
}

pub(crate) fn emit_state_cell(
    em: &mut Emitter<'_, Swift>,
    name: &str,
    ty: &str,
    init: &str,
    _subst: &HashMap<String, String>,
    router_start: Option<&str>,
) {
    // T-403.7: only redirect `route` state to a `NavigationPath` when the
    // enclosing component actually contains a Router primitive. A component
    // that merely has a state called `route` (but no Router) must emit a
    // regular `@State var` with its declared type.
    //
    // Audit fix: when a start destination is supplied, seed the
    // `NavigationPath` with it. The previous code emitted a bare
    // `NavigationPath()` regardless of `start_destination`, so a Router
    // with `initialRouteName: "settings"` still opened on an empty stack
    // — a real divergence from Kotlin's `NavHost(startDestination = …)`.
    if name == "route" {
        if let Some(start) = router_start {
            let escaped = <Swift as BackendText>::escape_text(start);
            if escaped.is_empty() {
                em.append_line("    @State private var route = NavigationPath()");
            } else {
                em.append_line(&format!(
                    "    @State private var route = NavigationPath([\"{escaped}\"])"
                ));
            }
            return;
        }
    }
    em.append_line(&format!("    @State private var {name}: {ty} = {init}"));
}

pub(crate) fn emit_sum_type(em: &mut Emitter<'_, Swift>, sum: &TypeDecl) {
    let name = &sum.name.name;
    em.append_line(&format!("enum {name} {{"));
    for variant in &sum.variants {
        let vname = &variant.name.name;
        if variant.fields.is_empty() {
            em.line(1, &format!("case {vname}"));
        } else {
            let params: Vec<String> = variant
                .fields
                .iter()
                .enumerate()
                .map(|(i, t)| format!("field{i}: {}", native_type::<Swift>(t, &HashMap::new())))
                .collect();
            em.line(1, &format!("case {vname}({})", params.join(", ")));
        }
    }
    em.append_line("}");
}

pub(crate) fn emit_match(em: &mut Emitter<'_, Swift>, id: flux_syntax::NodeId, indent: usize) {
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
    em.line(indent, &format!("switch {subject} {{"));
    let step = Swift::CHILD_STEP;
    for arm in &arms {
        match &arm.pattern.kind {
            flux_parser::MatchPatternKind::Wildcard => {
                em.line(indent + step, "default:");
                em.emit_expr_body(&arm.body, indent + 2 * step);
            }
            flux_parser::MatchPatternKind::Variant { name, fields } => {
                let binds: Vec<String> = fields
                    .iter()
                    .filter_map(|f| match f {
                        flux_parser::Pattern::Ident(id) => Some(id.name.clone()),
                        _ => None,
                    })
                    .collect();
                em.line(
                    indent + step,
                    &format!("case let .{}({}):", name.name, binds.join(", ")),
                );
                em.emit_expr_body(&arm.body, indent + 2 * step);
            }
            flux_parser::MatchPatternKind::Literal(lit) => {
                em.line(indent + step, &format!("case {}:", em.render(lit)));
                em.emit_expr_body(&arm.body, indent + 2 * step);
            }
            // Audit T-403.5: Guard pattern emits exact-type test (not default).
            flux_parser::MatchPatternKind::Guard { name, .. } => {
                em.line(indent + step, &format!("case let .{}(_):", name.name));
                em.emit_expr_body(&arm.body, indent + 2 * step);
            }
            _ => {
                em.line(indent + step, "default:");
                em.emit_expr_body(&arm.body, indent + 2 * step);
            }
        }
    }
    em.line(indent, "}");
}
