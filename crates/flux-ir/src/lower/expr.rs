//! UI-expression lowering for the lowering module (FLUX-088 split):
//! [`Lowerer::lower_expr`] packs the four UI-producing expression forms into
//! tree nodes — `If` (with the zero-arg-lambda `else` unwrap), the real
//! `ForEach` row-template lowering with the per-row `itemSlot` signal
//! (FLUX-072 / ADR-0050), `When` (lowered as an `If` node per spec FR-011) and
//! `Match` — each carrying its ADR-0027 signal-graph metadata.

use flux_syntax::{Child, ComponentId, Key, NodeId, NodeKind, Props};

use super::LoweringError;
use super::ids::{ExprNodeKind, expr_node_id_salted};
use crate::builder::Node;
use crate::lower::Lowerer;
use crate::lower::bytecode::collect_read_signals;

impl Lowerer<'_> {
    /// Lowers an expression into a single [`Child`] slot.
    pub(super) fn lower_expr(
        &mut self,
        expr: &flux_parser::Expr,
        owner: ComponentId,
    ) -> Result<Child, LoweringError> {
        match &expr.kind {
            flux_parser::ExprKind::Call {
                callee,
                args,
                trailing,
            } => self.lower_call(expr, callee, args, trailing.as_deref(), owner),
            flux_parser::ExprKind::If {
                cond,
                then_block,
                else_branch,
            } => {
                let id = expr_node_id_salted(expr, ExprNodeKind::If, self.inline_salt);
                let mut children = Vec::with_capacity(2);
                children.extend(self.lower_block(then_block, owner)?);
                if let Some(other) = else_branch {
                    // `else { block }` arrives as a zero-arg lambda per the
                    // parser; unwrap to its body block if so.
                    if let flux_parser::ExprKind::Lambda { params, body } = &other.kind {
                        if params.is_empty() {
                            children.extend(self.lower_block(body, owner)?);
                        } else {
                            children.push(self.lower_expr(other, owner)?);
                        }
                    } else {
                        children.push(self.lower_expr(other, owner)?);
                    }
                }
                let node = Node {
                    id,
                    kind: NodeKind::If,
                    component_id: owner,
                    props: Props::default(),
                    children,
                    handlers: vec![],
                    span: expr.span,
                };
                self.builder.pack(node);
                self.emit_signal_metadata(id, &[], &[cond])?;
                Ok(Child::Node(id))
            }
            flux_parser::ExprKind::ForEach {
                items: items_expr,
                key: key_expr,
                body,
            } => {
                let id = expr_node_id_salted(expr, ExprNodeKind::ForEach, self.inline_salt);
                // Real ForEach lowering (FLUX-072 / ADR-0050): lower the loop
                // body into the child nodes that the host reconciles per item.
                // The `item` binding is a runtime-scoped variable supplied by the
                // host per iteration. We allocate a dedicated per-ForEach signal
                // slot for `item` and bind it in `signal_scope` while lowering the
                // body, so every row prop thunk reads `itemSlot` (instead of an
                // unresolved free variable, which previously lowered to `Null`).
                // The host, on list-signal change, clones the row template once
                // per element, seeding a fresh per-row signal with `list[i]` and
                // rewriting the row thunk's `READ_SIGNAL itemSlot` to that id.
                let item_slot = self.next_signal();
                // Bind the `ForEach` loop variable to the per-row `itemSlot` so
                // row-body field accesses like `t.label` resolve to the scoped
                // signal instead of the enclosing list signal (FLUX-072 /
                // ADR-0050). The loop variable is declared either as the `key`
                // lambda's parameter (`ForEach(x, key: |t| …) { … t … }`) or as
                // a leading `binding =>` in the body block; fall back to "item"
                // only when neither is present (older `|item|` sources).
                let loop_var = body
                    .params
                    .first()
                    .and_then(|p| match p {
                        flux_parser::Pattern::Ident(ident) => Some(ident.name.clone()),
                        _ => None,
                    })
                    .or_else(|| {
                        if let flux_parser::ExprKind::Lambda { params, .. } = &key_expr.kind {
                            params.first().map(|p| p.name.name.clone())
                        } else {
                            None
                        }
                    })
                    .unwrap_or_else(|| "item".to_string());
                self.signal_scope.push((loop_var, item_slot));
                let row_children = self.lower_block(body, owner)?;
                self.signal_scope.pop();
                // `Child::Splice` carries the per-item child node ids as
                // `(Key, NodeId)` pairs (arena.rs encode/decode contract). The
                // key is the row's position in the source body; the host
                // re-binds each row to its list element at reconcile time
                // (FLUX-072 / ADR-0050).
                let items: Vec<(Key, NodeId)> = row_children
                    .into_iter()
                    .enumerate()
                    .flat_map(|(idx, child)| match child {
                        Child::Node(id) => vec![(Key::from(idx as u64), id)],
                        Child::Splice { items } => items,
                        _ => vec![],
                    })
                    .collect();
                let node = Node {
                    id,
                    kind: NodeKind::ForEach,
                    component_id: owner,
                    props: Props::default(),
                    children: vec![Child::Splice { items }],
                    handlers: vec![],
                    span: expr.span,
                };
                self.builder.pack(node);
                // `deps` carries the items-signal (list) so the host knows which
                // signal to watch; `layout` carries `itemSlot` so the host knows
                // which signal each row thunk reads for `item`.
                // Audit P2.13: include the key expression's signal reads so
                // a key like `|t| t.id` marks the node dirty when `id` changes.
                let mut deps = collect_read_signals(&[items_expr], &self.signal_scope);
                deps.extend(collect_read_signals(&[key_expr], &self.signal_scope));
                self.builder
                    .signal_metadata(id, deps, None, Vec::new(), Some(item_slot));
                Ok(Child::Node(id))
            }
            flux_parser::ExprKind::When {
                cond,
                then_block,
                otherwise,
            } => {
                // `when … { … } otherwise { … }` is the Flux conditional; the
                // codegen layer renders it as `if/else` (spec FR-011). Lowering
                // emits an `If` node whose children are the two branches'
                // UI producers.
                let id = expr_node_id_salted(expr, ExprNodeKind::If, self.inline_salt);
                let mut children = Vec::with_capacity(2);
                children.extend(self.lower_block(then_block, owner)?);
                if let Some(other) = otherwise {
                    children.extend(self.lower_block(other, owner)?);
                }
                let node = Node {
                    id,
                    kind: NodeKind::If,
                    component_id: owner,
                    props: Props::default(),
                    children,
                    handlers: vec![],
                    span: expr.span,
                };
                self.builder.pack(node);
                self.emit_signal_metadata(id, &[], &[cond])?;
                Ok(Child::Node(id))
            }
            flux_parser::ExprKind::Match { scrutinee, arms } => {
                let id = expr_node_id_salted(expr, ExprNodeKind::Match, self.inline_salt);
                let mut children = Vec::with_capacity(arms.len());
                for arm in arms {
                    children.push(self.lower_expr(&arm.body, owner)?);
                }
                let node = Node {
                    id,
                    kind: NodeKind::Match,
                    component_id: owner,
                    props: Props::default(),
                    children,
                    handlers: vec![],
                    span: expr.span,
                };
                self.builder.pack(node);
                self.emit_signal_metadata(id, &[], &[scrutinee])?;
                Ok(Child::Node(id))
            }
            other => Err(LoweringError::new(
                format!("unsupported expression in UI tree: {other:?}"),
                expr.span,
            )),
        }
    }
}
