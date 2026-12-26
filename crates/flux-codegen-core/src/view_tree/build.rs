//! The release-path structural walk: lowered arena + ADR-0027 bridge →
//! [`ViewNode`] tree.
//!
//! [`view_tree`] is the faithful equivalent of the dev-path AST reducer: roots
//! are the component declarations in arena order, each body is walked through
//! its lowered children, and control flow is recovered from the bridge's
//! expression spans.

use flux_ir::LoweredIr;
use flux_parser::{Arg, BlockItem, Expr, ExprKind, MatchPattern, MatchPatternKind};
use flux_syntax::{NodeId, NodeKind};

use super::node::{ViewNode, is_container, normalize_view_name};
use super::render::{canonicalize_expr, render_cond, render_expr, render_key};
use crate::bridge::{Bridge, expr_id};

/// Builds the structural view tree from the lowered arena + bridge — the release
/// path's faithful equivalent of the dev-path AST reducer.
///
/// Roots are the component *declarations* in arena order. Each declaration's body
/// is walked through its lowered children, recovering control-flow and view names
/// via the bridge.
#[must_use]
pub fn view_tree(lowered: &LoweredIr, bridge: &Bridge) -> Vec<ViewNode> {
    let mut roots = Vec::new();
    for id in lowered.arena.all_ids() {
        let Some(node) = lowered.arena.get(id) else {
            continue;
        };
        if node.kind() != NodeKind::Component {
            continue;
        }
        if let Some(comp) = bridge.component(id) {
            let name = comp.name.name.clone();
            let children = children_of(lowered, bridge, node);
            roots.push(ViewNode::Component { name, children });
        }
    }
    roots
}

fn children_of(lowered: &LoweredIr, bridge: &Bridge, node: flux_ir::NodeView<'_>) -> Vec<ViewNode> {
    let mut out = Vec::new();
    for child in node.children() {
        for id in child.node_ids() {
            node_from_lowered(lowered, bridge, id, &mut out);
        }
    }
    out
}

fn node_from_lowered(lowered: &LoweredIr, bridge: &Bridge, id: NodeId, out: &mut Vec<ViewNode>) {
    let Some(node) = lowered.arena.get(id) else {
        return;
    };
    match node.kind() {
        NodeKind::Component => {
            if let Some(comp) = bridge.component(id) {
                out.push(ViewNode::Primitive {
                    name: normalize_view_name(&comp.name.name),
                    props: vec![],
                    children: children_of(lowered, bridge, node),
                });
            } else {
                // Component *call* site: the ID is expression-tagged (ExprTag)
                // and the bridge has no declaration entry for it. Recover the
                // callee name from the arena's component_names table (keyed by
                // ComponentId) so the release tree matches the dev tree, which
                // treats all view calls as Primitives.
                let name = lowered
                    .component_names
                    .iter()
                    .find(|(cid, _)| *cid == node.component_id())
                    .map(|(_, n)| n.clone())
                    .unwrap_or_else(|| "<anon>".to_owned());
                let children = if is_container(&normalize_view_name(&name)) {
                    children_of(lowered, bridge, node)
                } else {
                    Vec::new()
                };
                out.push(ViewNode::Primitive {
                    name: normalize_view_name(&name),
                    props: vec![],
                    children,
                });
            }
        }
        NodeKind::Primitive => {
            let name = bridge.expr(id).and_then(callee_name).unwrap_or_else(|| {
                lowered
                    .component_names
                    .iter()
                    .find(|(cid, _)| *cid == node.component_id())
                    .map(|(_, n)| n.clone())
                    .unwrap_or_else(|| "<anon>".to_owned())
            });
            let normalized = normalize_view_name(&name);
            match normalized.as_str() {
                "Router" => out.push(ViewNode::Router {
                    children: children_of(lowered, bridge, node),
                }),
                "Screen" => out.push(ViewNode::Screen {
                    route: screen_route(bridge, id),
                    children: children_of(lowered, bridge, node),
                }),
                _ => {
                    let children = if is_container(&normalized) {
                        children_of(lowered, bridge, node)
                    } else {
                        Vec::new()
                    };
                    out.push(ViewNode::Primitive {
                        name: normalized,
                        props: vec![],
                        children,
                    });
                }
            }
        }
        _ => {
            if let Some(expr) = bridge.expr(id) {
                emit_control_flow(lowered, bridge, expr, out);
            }
        }
    }
}

fn emit_control_flow(lowered: &LoweredIr, bridge: &Bridge, expr: &Expr, out: &mut Vec<ViewNode>) {
    match &expr.kind {
        ExprKind::If {
            cond,
            then_block,
            else_branch,
        } => out.push(ViewNode::If {
            cond: render_cond(cond),
            then_branch: reduce_block(lowered, bridge, then_block),
            else_branch: reduce_else(lowered, bridge, else_branch.as_deref()),
        }),
        ExprKind::When {
            cond,
            then_block,
            otherwise,
        } => out.push(ViewNode::If {
            cond: render_cond(cond),
            then_branch: reduce_block(lowered, bridge, then_block),
            else_branch: otherwise
                .as_ref()
                .map(|b| reduce_block(lowered, bridge, b))
                .unwrap_or_default(),
        }),
        ExprKind::ForEach { items, key, .. } => out.push(ViewNode::ForEach {
            collection: canonicalize_expr(&render_expr(items)),
            key_path: render_key(key),
        }),
        ExprKind::Match {
            scrutinee, arms, ..
        } => out.push(ViewNode::Match {
            scrutinee: canonicalize_expr(&render_expr(scrutinee)),
            arms: arms
                .iter()
                .map(|arm| {
                    let mut body = Vec::new();
                    node_from_lowered_arm(lowered, bridge, &arm.body, &mut body);
                    (pattern_label(&arm.pattern), body)
                })
                .collect(),
        }),
        _ => {}
    }
}

fn reduce_block(lowered: &LoweredIr, bridge: &Bridge, block: &flux_parser::Block) -> Vec<ViewNode> {
    let mut out = Vec::new();
    for item in &block.items {
        if let BlockItem::Expr(expr) = item {
            let id = expr_id(expr.span);
            node_from_lowered(lowered, bridge, id, &mut out);
        }
    }
    out
}

fn reduce_else(lowered: &LoweredIr, bridge: &Bridge, else_branch: Option<&Expr>) -> Vec<ViewNode> {
    let mut out = Vec::new();
    if let Some(expr) = else_branch {
        match &expr.kind {
            ExprKind::Lambda { body, .. } => out.extend(reduce_block(lowered, bridge, body)),
            ExprKind::If { .. } => {
                let id = expr_id(expr.span);
                node_from_lowered(lowered, bridge, id, &mut out);
            }
            _ => {}
        }
    }
    out
}

fn node_from_lowered_arm(
    lowered: &LoweredIr,
    bridge: &Bridge,
    expr: &Expr,
    out: &mut Vec<ViewNode>,
) {
    let id = expr_id(expr.span);
    node_from_lowered(lowered, bridge, id, out);
}

fn screen_route(bridge: &Bridge, id: NodeId) -> String {
    let Some(expr) = bridge.expr(id) else {
        return String::new();
    };
    if let ExprKind::Call { args, .. } = &expr.kind {
        for arg in args {
            match arg {
                Arg::Named { name, value } if name.name == "route" => {
                    return canonicalize_expr(&render_expr(value));
                }
                Arg::Positional(value) => return canonicalize_expr(&render_expr(value)),
                _ => {}
            }
        }
    }
    String::new()
}

fn pattern_label(pattern: &MatchPattern) -> String {
    match &pattern.kind {
        MatchPatternKind::Wildcard => "_".to_owned(),
        MatchPatternKind::Variant { name, .. } => name.name.clone(),
        MatchPatternKind::Literal(expr) => canonicalize_expr(&render_expr(expr)),
        MatchPatternKind::Guard { name, .. } => name.name.clone(),
        _ => "<pattern>".to_owned(),
    }
}

/// Recovers the callee name from a call expression.
fn callee_name(expr: &Expr) -> Option<String> {
    match &expr.kind {
        ExprKind::Ident(ident) => Some(ident.name.clone()),
        ExprKind::Field { field, .. } => Some(field.name.clone()),
        _ => None,
    }
}
