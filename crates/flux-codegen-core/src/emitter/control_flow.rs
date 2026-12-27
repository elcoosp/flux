//! Conditional, loop, and navigation emission for [`Emitter`]: `if`/`when`
//! branches, `ForEach`, `Router`, `Screen`, and the backend-delegated `match`.

use flux_parser::ExprKind;
use flux_syntax::NodeId;

use super::Emitter;
use crate::backend::Backend;
use crate::expressions::render_expr;

impl<'a, B: Backend> Emitter<'a, B> {
    /// Emits an `if`/`when` branch as native conditional source.
    pub(crate) fn emit_if(&mut self, id: NodeId, indent: usize) {
        let Some(expr) = self.bridge.expr(id) else {
            return;
        };
        let (cond, then_children, else_children): (&flux_parser::Expr, Vec<NodeId>, Vec<NodeId>) =
            match &expr.kind {
                ExprKind::If {
                    cond,
                    then_block,
                    else_branch,
                } => {
                    let then = self.block_children(then_block);
                    let els = match else_branch {
                        Some(b) => self.branch_children(b),
                        None => Vec::new(),
                    };
                    (cond, then, els)
                }
                ExprKind::When {
                    cond,
                    then_block,
                    otherwise,
                } => {
                    let then = self.block_children(then_block);
                    let els = match otherwise {
                        Some(b) => self.block_children(b),
                        None => Vec::new(),
                    };
                    (cond, then, els)
                }
                _ => return,
            };
        let cond_text = render_expr::<B>(cond);
        self.line(indent, &B::if_open(&cond_text));
        self.emit_children(then_children, indent + B::CHILD_STEP);
        if !else_children.is_empty() {
            self.line(indent, "} else {");
            self.emit_children(else_children, indent + B::CHILD_STEP);
        }
        self.line(indent, "}");
    }

    /// Emits a `Screen` destination. Swift emits a `// Screen route:` comment
    /// and inlines the body at the same indent; Kotlin opens a `composable(...)`
    /// block. The body is emitted by the backend via `screen_open`/`screen_close`.
    pub(crate) fn emit_screen(&mut self, id: NodeId, indent: usize) {
        let Some(expr) = self.bridge.expr(id) else {
            return;
        };
        let ExprKind::Call { args, trailing, .. } = &expr.kind else {
            return;
        };
        let route = args
            .first()
            .map(|a| render_expr::<B>(a.value()))
            .unwrap_or_else(|| "\"\"".to_owned());
        self.line(indent, &B::screen_open(&route));
        if let Some(block) = trailing {
            self.emit_block_body(block, indent + B::SCREEN_BODY_STEP);
        }
        let close = B::screen_close();
        if !close.is_empty() {
            self.line(indent, &close);
        }
    }

    /// Emits a `ForEach` collection view using backend-specific open/close forms.
    pub(crate) fn emit_for_each(&mut self, id: NodeId, indent: usize) {
        let Some(expr) = self.bridge.expr(id) else {
            return;
        };
        let ExprKind::ForEach { items, key, body } = &expr.kind else {
            return;
        };
        let collection = render_expr::<B>(items);
        let key = B::key_extractor(key);
        let element = match body.params.first() {
            Some(flux_parser::Pattern::Ident(id)) => id.name.clone(),
            _ => "item".to_owned(),
        };
        self.line(indent, &B::for_each_open(&collection, &key, &element));
        self.emit_block_body(body, indent + B::CHILD_STEP);
        self.line(indent, &B::for_each_close());
    }

    /// Emits a `Router` navigation container.
    ///
    /// For Kotlin (children before close): `router_open()` → children → `router_close()` → (no-op `router_destination_close`).
    /// For Swift (children after close): `router_open()` → `router_close()` → children → `router_destination_close()`.
    pub(crate) fn emit_router(&mut self, id: NodeId, indent: usize) {
        let _node = self.lowered.arena.get(id);
        // Audit T-403.7: derive startDestination from initialRouteName prop.
        let node = self.lowered.arena.get(id);
        let start_destination = match node {
            Some(n) => {
                let route_idx = flux_ir::lower::prop_index_for_name("initialRouteName");
                // Audit T-403.7: resolve the route string through the arena's
                // string table instead of `Value::to_string()` (which does not
                // exist — interned strings are `StringId`, not `Display`).
                // Audit fix: route the interned string through the backend's
                // text escaper before embedding it as a quoted literal. A raw
                // route containing `"`, `\`, `$` or a newline previously
                // produced broken (or injectable) Kotlin/Swift.
                let route = n
                    .props()
                    .get_str(route_idx, self.lowered.arena.string_table())
                    .unwrap_or("home");
                format!("\"{}\"", B::escape_text(route))
            }
            None => "\"home\"".to_string(),
        };
        self.line(indent, &B::router_open(&start_destination));
        if !B::ROUTER_CHILDREN_AFTER_CLOSE {
            self.emit_children_under_router(id, indent + B::CHILD_STEP);
            self.line(indent, &B::router_close());
        } else {
            self.line(indent, &B::router_close());
            self.emit_children_under_router(id, indent + B::CHILD_STEP);
        }
        let dest_close = B::router_destination_close();
        if !dest_close.is_empty() {
            self.line(indent, &dest_close);
        }
    }

    /// Emits the children of a `Router` node (its Screen destinations).
    fn emit_children_under_router(&mut self, id: NodeId, indent: usize) {
        let Some(node) = self.lowered.arena.get(id) else {
            return;
        };
        let ids = Self::child_ids(node);
        self.emit_children(ids, indent);
    }

    /// Emits a `match` over an algebraic data type by delegating to the backend.
    pub(crate) fn emit_match(&mut self, id: NodeId, indent: usize) {
        B::emit_match(self, id, indent);
    }
}
