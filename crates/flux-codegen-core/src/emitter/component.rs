//! Component-declaration emission for [`Emitter`]: monomorphised struct
//! headers, state cells, and the Router start-destination scan.

use std::collections::HashMap;

use super::Emitter;
use crate::backend::Backend;
use crate::model::ComponentMeta;
use flux_parser::{Arg, ExprKind};
use flux_syntax::NodeId;

impl<'a, B: Backend> Emitter<'a, B> {
    /// Emits one component.
    pub(crate) fn emit_component(&mut self, id: NodeId) {
        let Some(comp) = self.bridge.component(id) else {
            B::emit_placeholder_component(self, id);
            return;
        };
        self.current_id = id;
        let meta = ComponentMeta::new(comp);
        let name = &comp.name.name;
        let generics = meta.generic_clause();

        // Roadmap Phase 1 (monomorphisation): a generic declaration (`Counter[T]`)
        // never ships as one parametric native type. For each concrete type
        // argument resolved by the type checker we emit a *separate*,
        // non-generic native struct (`Counter_Int`), so the runtime keeps the
        // type argument and the host gets a distinct component kind.
        //
        // The specialised names come from `LoweredIr::monomorphizations` (the
        // source of truth the lowering pass built from `TypedAST::instantiations`);
        // they match the `component_names` entries the caller nodes already carry,
        // so call sites such as `Counter(initial: 0)` resolve to `Counter_Int`
        // without any emitter-side mapping. When a generic has no recorded
        // instantiations we fall back to emitting it parametrically so the
        // generated source still compiles (a generic declared but never used).
        if !generics.is_empty() {
            let monos: Vec<flux_ir::lower::Monomorphization> = self
                .lowered
                .monomorphizations
                .iter()
                .filter(|m| m.name == *name)
                .cloned()
                .collect();
            if monos.is_empty() {
                // Audit fix: pass the actual `generics` string, not `""`.
                // The comment above this branch says the fallback emits the
                // component "parametrically so the generated source still
                // compiles", but passing `""` dropped the `<T>` clause while
                // prop/state types still rendered `T` — producing
                // `@Composable fun Counter(initial: T)` with `T` out of scope
                // (non-compiling) or `struct Counter: View { let initial: T }`
                // in Swift. The declared generic parameters are now emitted.
                Self::emit_one_component(self, name, &generics, &meta);
            } else {
                for mono in &monos {
                    // Build the parameter→argument substitution for this
                    // instantiation: the generic's declared params in source order
                    // paired with the resolved concrete args, so prop/state types
                    // render concretely (e.g. `T` → `Int`).
                    let subst = mono
                        .args
                        .iter()
                        .enumerate()
                        .filter_map(|(i, arg)| {
                            meta.decl
                                .generics
                                .get(i)
                                .map(|g| (g.name.name.clone(), arg.clone()))
                        })
                        .collect();
                    Self::emit_one_component_subst(self, &mono.mangled, "", &meta, subst);
                }
            }
            return;
        }

        Self::emit_one_component(self, name, &generics, &meta);
    }

    /// Emits a single component declaration (header + state + body + footer) at
    /// `name`, with `generics` as its `<…>` clause (empty for a specialised
    /// monomorphisation). Uses the emitter's current `subst` for type rendering.
    fn emit_one_component(
        em: &mut Emitter<'_, B>,
        name: &str,
        generics: &str,
        meta: &ComponentMeta<'_>,
    ) {
        Self::emit_one_component_subst(em, name, generics, meta, HashMap::new());
    }

    /// Like [`Emitter::emit_one_component`] but with an explicit
    /// generic-parameter substitution (used when emitting a specialised struct).
    fn emit_one_component_subst(
        em: &mut Emitter<'_, B>,
        name: &str,
        generics: &str,
        meta: &ComponentMeta<'_>,
        subst: HashMap<String, String>,
    ) {
        // Emit the header with the param substitution, then store it on `em` so
        // `emit_state` (which reads `self.subst`) renders concrete types too.
        // Passing `&subst` before the move avoids re-borrowing `em` both ways.
        B::emit_component_header(em, name, generics, meta, &subst);
        em.subst = subst;
        if !meta.is_pure {
            em.emit_state(meta);
        }
        B::emit_body_open(em);
        let body_indent = B::component_body_indent();
        let node = em.lowered.arena.get(em.current_id).expect("component node");
        em.emit_children(Self::child_ids(node), body_indent);
        B::emit_component_footer(em);
        em.subst = HashMap::new();
    }

    /// Emits `@State`/remember state cells for a component.
    fn emit_state(&mut self, meta: &ComponentMeta<'_>) {
        // T-403.7: detect whether this component body contains a `Router`
        // primitive so the Swift backend only redirects a `route` state into
        // `NavigationPath()` for genuine Router components, not any component
        // that happens to have a `route` state variable.
        let router_start = meta_router_start(meta);
        for state in meta.states() {
            let ty = match &state.ty {
                Some(t) => crate::model::native_type::<B>(t, &self.subst),
                None => B::any_type().to_owned(),
            };
            let init = crate::expressions::render_expr::<B>(&state.init);
            let subst_ref = self.subst.clone();
            B::emit_state_cell(
                self,
                &state.name.name,
                &ty,
                &init,
                &subst_ref,
                router_start.as_deref(),
            );
        }
    }
}

/// Scans a component's AST body for a `Router` call and returns the route
/// string to seed its `initialRouteName` with. `None` when the component has
/// no Router. `Some("home")` when the Router has no `initialRouteName` arg
/// (matching the shared `emit_router` fallback).
///
/// Audit fix: this used to return `bool` and *only* signal "has router",
/// which drove the Swift `route` state-cell to emit a bare
/// `NavigationPath()` — the declared start destination was silently dropped,
/// so the app always landed on an empty stack (a real backend divergence
/// from Kotlin's `NavHost(startDestination = ...)`). Returning the start
/// route lets the state cell seed the `NavigationPath([...])`.
fn meta_router_start(meta: &ComponentMeta<'_>) -> Option<String> {
    for item in &meta.decl.body.items {
        if let flux_parser::BlockItem::Expr(expr) = item {
            if let ExprKind::Call { callee, args, .. } = &expr.kind {
                if let ExprKind::Ident(ident) = &callee.kind {
                    if ident.name == "Router" {
                        return router_start_destination(args);
                    }
                }
            }
        }
    }
    None
}

/// Extracts the seeded start destination from a `Router` call's args:
/// `initialRouteName`'s literal text parts, else `"home"`.
fn router_start_destination(args: &[Arg]) -> Option<String> {
    for arg in args {
        if let flux_parser::Arg::Named { name, value } = arg {
            if name.name == "initialRouteName" {
                if let ExprKind::Str(parts) = &value.kind {
                    // Concatenate literal text parts; interpolations
                    // in `initialRouteName` are unsupported in the
                    // MLP and are skipped (the seeded route would
                    // need a runtime value).
                    let mut text = String::new();
                    for part in parts {
                        match part {
                            flux_parser::StrPart::Text(t) => text.push_str(t),
                            flux_parser::StrPart::Interp(_) => {}
                            _ => {}
                        }
                    }
                    return Some(text);
                }
            }
        }
    }
    Some("home".to_string())
}
