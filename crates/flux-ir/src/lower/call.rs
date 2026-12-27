//! Call-site lowering for the lowering module (FLUX-088 split):
//! [`Lowerer::lower_call`] (primitive vs user-`compo` node kinds, generic
//! specialisation via the [`super::mono`] table), [`Lowerer::collect_call_props`]
//! (positional/named/trailing prop collection with stable prop indices) and
//! [`Lowerer::try_inline_component`] (the FLUX-072 inlining that binds a
//! component body's props to the call-site argument signals).

use flux_parser::ComponentDecl;
use flux_syntax::{Child, ComponentId, NodeId, NodeKind, Props, Value};

use super::LoweringError;
use super::ids::{ExprNodeKind, expr_node_id_salted};
use crate::builder::Node;
use crate::lower::Lowerer;

/// The lowered prop fields of one call site plus the original prop value
/// expressions (the latter feed the ADR-0027 T14 prop thunk, so the compiled
/// thunk reads the same expressions the props came from).
type CallProps<'arg> = (
    Vec<(flux_syntax::PropIdx, Value)>,
    Vec<(flux_syntax::PropIdx, &'arg flux_parser::Expr)>,
);

impl Lowerer<'_> {
    /// Lowers a call `callee(args) { trailing }` into a single [`Child::Node`].
    pub(super) fn lower_call(
        &mut self,
        expr: &flux_parser::Expr,
        callee: &flux_parser::Expr,
        args: &[flux_parser::Arg],
        trailing: Option<&flux_parser::Block>,
        owner: ComponentId,
    ) -> Result<Child, LoweringError> {
        let name = match &callee.kind {
            flux_parser::ExprKind::Ident(ident) => ident.name.clone(),
            _ => {
                return Err(LoweringError::new(
                    "call callee must be an identifier".to_owned(),
                    callee.span,
                ));
            }
        };

        let id = expr_node_id_salted(expr, ExprNodeKind::Primitive, self.inline_salt);
        // A call to a generic component resolves to its *specialised* name
        // (`Counter[Int]` → `Counter_Int`) so each instantiation gets its own
        // `ComponentId` and the release backends emit one native type per
        // instantiation (roadmap Phase 1). Non-generic calls keep their name.
        let interned = self.mono.next_specialised(&name).unwrap_or(name.clone());
        let component_id = self.intern_component(&interned);
        // A user-defined `compo` call lowers as `NodeKind::Component` (tag 0) so
        // the host's `adapterFor` resolves it through the component table and,
        // when no adapter exists, degrades to the container fallback. Primitive
        // calls (`Text`, `Column`, …) lower as `NodeKind::Primitive` (tag 1) so
        // the host maps them to their registered adapter. The `component_id` is
        // always set to the interned component name regardless, preserving the
        // shared-component table for both paths.
        //
        // The membership check must use the SOURCE name: `component_decls` is
        // keyed by the name the author wrote, while `interned` is the
        // monomorphized mangle (`Counter[Int]` → `Counter_Int`), which is
        // never a key — so generic user components used to lower as
        // `NodeKind::Primitive` and the host resolved them through the
        // primitive adapter table instead.
        let is_user_compo = self.component_decls.contains_key(&name);

        // Inline a declared component's body at the call site when every prop
        // maps to an in-scope identifier (e.g. `TaskRow(task: item, …)` inside a
        // `ForEach`, where `item` resolves to the per-row `itemSlot`). This
        // binds the body's field accesses to the real argument signals instead
        // of an unseeded component-global prop signal — the "tasks not
        // rendered" bug (FLUX-072). Falls back to the normal component-instance
        // path when inlining isn't possible.
        let inline_children = if is_user_compo && interned == name {
            // Look up by the SOURCE name (see the `is_user_compo` note above):
            // the interned name is the monomorphized mangle for generic calls
            // and is never a `component_decls` key.
            //
            // Inlining is skipped for monomorphized (`interned != name`) calls:
            // a generic instantiation must lower as a specialised
            // `NodeKind::Component` (`Counter_Int`) so the release backends
            // emit one native type per instantiation (roadmap Phase 1) —
            // splicing the generic body here would drop the specialised
            // component node entirely.
            let comp = self.component_decls.get(&name).unwrap().clone();
            self.try_inline_component(&comp, args, trailing, owner, id)?
        } else {
            None
        };

        // Build props from positional + named args, plus any trailing block
        // prop entries, retaining the original prop expressions for the
        // ADR-0027 T14 prop thunk.
        let mut handlers: Vec<flux_syntax::HandlerId> = Vec::new();
        let (fields, prop_exprs) =
            self.collect_call_props(expr, args, trailing, owner, &mut handlers)?;

        let props = Props::from_fields(fields);
        let children = match &inline_children {
            Some(c) => c.clone(),
            None => {
                if let Some(block) = trailing {
                    self.lower_block(block, owner)?
                } else {
                    vec![]
                }
            }
        };

        let node = Node {
            id,
            kind: if is_user_compo {
                NodeKind::Component
            } else {
                NodeKind::Primitive
            },
            component_id,
            props,
            children,
            handlers,
            span: expr.span,
        };
        self.builder.pack(node);
        self.emit_signal_metadata(id, &prop_exprs, &[])?;
        Ok(Child::Node(id))
    }

    /// Collects a call's props from positional + named args, plus any trailing
    /// block prop entries. Positional args take the next sequential PropIdx;
    /// named args map to a stable PropIdx derived from their name so the
    /// prop layout is stable across edits.
    ///
    /// Returns the lowered prop fields and the original prop value expressions
    /// (retained for the ADR-0027 T14 prop thunk — the compiled thunk reads the
    /// same expressions the props came from, a single source of truth with
    /// `signal_deps`). Handler ids accumulated while lowering values are
    /// appended to `handlers`.
    fn collect_call_props<'arg>(
        &mut self,
        expr: &flux_parser::Expr,
        args: &'arg [flux_parser::Arg],
        trailing: Option<&'arg flux_parser::Block>,
        owner: ComponentId,
        handlers: &mut Vec<flux_syntax::HandlerId>,
    ) -> Result<CallProps<'arg>, LoweringError> {
        let mut fields: Vec<(flux_syntax::PropIdx, Value)> = Vec::new();
        let mut prop_exprs: Vec<(flux_syntax::PropIdx, &flux_parser::Expr)> = Vec::new();
        let mut next_positional: u16 = 0;

        for arg in args {
            let (idx, value) = match arg {
                flux_parser::Arg::Positional(e) => {
                    let idx = flux_syntax::PropIdx::from(next_positional);
                    next_positional = next_positional.saturating_add(1);
                    (idx, self.lower_value(e, owner, handlers)?)
                }
                flux_parser::Arg::Named {
                    name: arg_name,
                    value,
                } => {
                    let idx = self.intern_prop_index(&arg_name.name)?;
                    (idx, self.lower_value(value, owner, handlers)?)
                }
                _ => {
                    return Err(LoweringError::new(
                        "unsupported argument form".to_owned(),
                        expr.span,
                    ));
                }
            };
            prop_exprs.push((idx, arg.value()));
            fields.push((idx, value));
        }

        if let Some(block) = trailing {
            for item in &block.items {
                if let flux_parser::BlockItem::Prop { name, value } = item {
                    let idx = self.intern_prop_index(&name.name)?;
                    let v = self.lower_value(value, owner, handlers)?;
                    prop_exprs.push((idx, value));
                    fields.push((idx, v));
                }
            }
        }

        Ok((fields, prop_exprs))
    }

    /// Attempts to inline a component call: lowers the component body with its
    /// `prop`s bound to the call-site argument signals. Returns `Some(children)`
    /// when every prop maps to an in-scope identifier (the common case, e.g.
    /// `TaskRow(task: item, …)` inside a `ForEach` where `item` resolves to the
    /// per-row `itemSlot`); `None` otherwise, in which case the caller falls
    /// back to the regular component-instance path.
    ///
    /// Inlining is what makes a component used inside a `ForEach` read the
    /// row's own values instead of an unseeded component-global prop signal
    /// (the "tasks not rendered" bug, FLUX-072).
    fn try_inline_component(
        &mut self,
        comp: &ComponentDecl,
        args: &[flux_parser::Arg],
        trailing: Option<&flux_parser::Block>,
        owner: ComponentId,
        call_site_id: NodeId,
    ) -> Result<Option<Vec<Child>>, LoweringError> {
        // Map prop name → argument expression.
        let mut arg_by_prop: std::collections::HashMap<String, &flux_parser::Expr> =
            std::collections::HashMap::new();
        for arg in args {
            match arg {
                flux_parser::Arg::Named { name, value } => {
                    arg_by_prop.insert(name.name.clone(), value);
                }
                flux_parser::Arg::Positional(_) => return Ok(None),
                _ => return Ok(None),
            }
        }
        if let Some(block) = trailing {
            for item in &block.items {
                if let flux_parser::BlockItem::Prop { name, value } = item {
                    arg_by_prop.insert(name.name.clone(), value);
                }
            }
        }
        // Every prop must map to an in-scope identifier we can resolve to a
        // signal; otherwise inlining isn't safe and we fall back.
        let mut bindings: Vec<(String, flux_syntax::SignalId)> =
            Vec::with_capacity(comp.props.len());
        for prop in &comp.props {
            let Some(expr) = arg_by_prop.get(&prop.name.name) else {
                return Ok(None);
            };
            let flux_parser::ExprKind::Ident(ident) = &expr.kind else {
                return Ok(None);
            };
            let Some(sig) = self
                .signal_scope
                .iter()
                .find(|(n, _)| n == &ident.name)
                .map(|(_, s)| *s)
            else {
                return Ok(None);
            };
            bindings.push((prop.name.name.clone(), sig));
        }
        // Lower the body with the component's props bound to the argument
        // signals (e.g. `task` → `itemSlot`), so field accesses inside the
        // body read the per-row values directly.
        for (name, sig) in &bindings {
            self.signal_scope.push((name.clone(), *sig));
        }
        // Salt every child id with the call-site's own NodeId so two
        // instantiations of the same component body don't alias in the
        // arena (audit C6). The call-site id is the `id` computed for the
        // `ComponentCall` node in `lower_call` — passed here as `owner`.
        let saved_salt = self.inline_salt;
        self.inline_salt = Some(call_site_id);
        let children = self.lower_block(&comp.body, owner)?;
        self.inline_salt = saved_salt;
        for _ in &bindings {
            self.signal_scope.pop();
        }
        Ok(Some(children))
    }
}
