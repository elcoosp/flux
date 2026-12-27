//! Structural node traversal for [`Emitter`]: the `emit_node` dispatch and the
//! block/branch child-collection helpers shared by every renderer.

use flux_parser::{Block, Expr, ExprKind};
use flux_syntax::{ComponentId, NodeId};

use super::Emitter;
use crate::backend::Backend;

impl<'a, B: Backend> Emitter<'a, B> {
    /// Dispatches a single node to its structural renderer.
    pub fn emit_node(&mut self, id: NodeId, indent: usize) {
        let Some(node) = self.lowered.arena.get(id) else {
            return;
        };
        match node.kind() {
            flux_syntax::NodeKind::Component => {
                let component_id = node.component_id();
                self.emit_component_call(id, indent, component_id);
            }
            flux_syntax::NodeKind::Primitive => self.emit_primitive(id, indent),
            flux_syntax::NodeKind::If => self.emit_if(id, indent),
            flux_syntax::NodeKind::ForEach => self.emit_for_each(id, indent),
            flux_syntax::NodeKind::Match => self.emit_match(id, indent),
            _ => {}
        }
    }

    /// Emits a `NodeKind::Component` node, which is either a component
    /// *declaration* (its ID is a `DeclTag` ID that the bridge recognises) or a
    /// component *call* (its ID is an `ExprTag` ID that the bridge doesn't
    /// store). For a declaration the callee's resolved name is emitted directly;
    /// for a call, fall back to the arena's `component_names` table — keyed by
    /// `ComponentId` — to recover the callee name (e.g. `Profile`).
    ///
    /// Component call site: resolve the name from the interned
    /// component_names table keyed by ComponentId, and render
    /// the call's arguments. The args previously went missing
    /// here: generic user components used to lower as
    /// `NodeKind::Primitive` (kind-tag bug), which routed them
    /// through the primitive fallback that does render args —
    /// once the kind was fixed the call site degraded to
    /// `Counter_Int()` with no props (round-21).
    fn emit_component_call(&mut self, id: NodeId, indent: usize, component_id: ComponentId) {
        if let Some(comp) = self.bridge.component(id) {
            let name = &comp.name.name;
            let resolved = self
                .lowered
                .component_names
                .iter()
                .find(|(cid, _)| *cid == component_id)
                .map(|(_, n)| n.clone())
                .unwrap_or_else(|| name.to_owned());
            self.line(indent, &format!("{resolved}()"));
        } else {
            let resolved = self
                .lowered
                .component_names
                .iter()
                .find(|(cid, _)| *cid == component_id)
                .map(|(_, n)| n.clone())
                .unwrap_or_else(|| format!("FluxComponent_{}", id));
            let args = self
                .bridge
                .expr(id)
                .and_then(|expr| match &expr.kind {
                    flux_parser::ExprKind::Call { args, .. } => Some(Self::render_args(args)),
                    _ => None,
                })
                .unwrap_or_default();
            self.line(indent, &format!("{resolved}({args})"));
        }
    }

    /// Emits a list of child nodes at `indent` levels of indentation.
    pub fn emit_children(&mut self, ids: Vec<NodeId>, indent: usize) {
        for child in ids {
            self.emit_node(child, indent);
        }
    }

    /// Emits a block's UI children (the parts that lower to nodes).
    pub fn emit_block_body(&mut self, block: &Block, indent: usize) {
        for item in &block.items {
            if let flux_parser::BlockItem::Expr(expr) = item {
                let id = crate::bridge::expr_id(expr.span);
                if self.lowered.arena.get(id).is_some() {
                    self.emit_node(id, indent);
                }
            }
        }
    }

    /// Emits the lowered node for a single expression body (used by match arms).
    pub fn emit_expr_body(&mut self, expr: &Expr, indent: usize) {
        let id = crate::bridge::expr_id(expr.span);
        if self.lowered.arena.get(id).is_some() {
            self.emit_node(id, indent);
        }
    }

    /// Returns the lowered child ids of `block`'s UI-producing expressions.
    pub fn block_children(&self, block: &Block) -> Vec<NodeId> {
        let mut ids = Vec::new();
        for item in &block.items {
            if let flux_parser::BlockItem::Expr(expr) = item {
                let id = crate::bridge::expr_id(expr.span);
                if self.lowered.arena.get(id).is_some() {
                    ids.push(id);
                }
            }
        }
        ids
    }

    /// Returns the lowered child ids of an `else`/`otherwise` branch, which may
    /// arrive either as a bare block or as a zero-arg lambda `{ … }`.
    pub fn branch_children(&self, branch: &Expr) -> Vec<NodeId> {
        match &branch.kind {
            ExprKind::Lambda { params, body } if params.is_empty() => self.block_children(body),
            _ => {
                let id = crate::bridge::expr_id(branch.span);
                if self.lowered.arena.get(id).is_some() {
                    vec![id]
                } else {
                    Vec::new()
                }
            }
        }
    }

    /// Emits the body of a trailing block (component children) at `indent`.
    pub fn emit_trailing_or_children(
        &mut self,
        trailing: Option<&Block>,
        id: NodeId,
        indent: usize,
    ) {
        if let Some(block) = trailing {
            self.emit_block_body(block, indent);
        } else {
            let Some(node) = self.lowered.arena.get(id) else {
                return;
            };
            self.emit_children(Self::child_ids(node), indent);
        }
    }
}
