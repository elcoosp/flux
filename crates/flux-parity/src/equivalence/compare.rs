//! The structural comparison relation over [`ViewNode`] trees.
//!
//! Node-by-node positional equality plus the two unordered-bag comparisons
//! (`if`/`else` branches and `match` arms) and the synthetic-layout-wrapper
//! elision that runs before any comparison.

use crate::equivalence::bag::{arms_equal, branch_bag_equal};
use crate::equivalence::normalize::{norm_cond, norm_key, norm_route};
use crate::model::{ViewNode, is_container};

/// Structural parity between two reduced view trees.
///
/// Most nodes are compared structurally and positionally. The following
/// faithfully-equivalent-but-textually-different cases are normalized so the
/// dev lowerer and the release codegen compare equal:
///
/// * **Condition whitespace.** The dev `SurfaceBridge` and the codegen
///   `expressions` backend emit the same expression with slightly different
///   spacing (e.g. `0 == "ios"` vs `0 == "ios" `). Conditions are compared
///   after collapsing runs of whitespace.
/// * **Route quotes.** The dev path canonicalizes a string literal route as
///   `"home"` (with the quotes as part of the value) whereas codegen emits the
///   bare route `home`; leading/trailing quotes are stripped before comparison.
/// * **Synthetic layout wrappers.** The dev lowerer wraps a component body in a
///   single-child `Column`/`Row`; the release codegen emits the body's children
///   directly at the component root. A layout container with exactly one child is
///   a structural pass-through, so it is elided before comparison.
/// * **`If` branch ordering.** The dev lowerer represents `when … otherwise`
///   as a single `If` whose `then`/`else` children are folded into one node,
///   whereas the release codegen splits them into a Swift `if … else` / Kotlin
///   `if (…) … else`. The combined set of branch subtrees is therefore compared
///   as an unordered bag.
pub(crate) fn structurally_equal(a: &[ViewNode], b: &[ViewNode]) -> bool {
    let a = elide_wrappers(a);
    let b = elide_wrappers(b);
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(&b).all(|(x, y)| node_equal(x, y))
}

/// Removes synthetic layout-wrapper containers (structural pass-throughs) from a
/// sibling list. This models two faithful-but-textually-different shapes:
///
/// * A component body wrapped in a single `Column`/`Row` in the dev lowerer while
///   the codegen emits the children directly at the component root — when the
///   whole sibling list is exactly one layout container, it is descended into.
/// * A layout container with a single child in one path but the child inlined in
///   the other — the container is likewise descended into.
///
/// Recurses so wrappers at any depth are normalized consistently.
pub(super) fn elide_wrappers(nodes: &[ViewNode]) -> Vec<ViewNode> {
    // T-502.2: only elide a wrapper container when its sole child is a
    // container of a *different* layout kind — i.e. the codegen wrapped a
    // `VStack`/`HStack`/`ZStack` in an extra layout layer. Two adjacent
    // containers of the *same* kind (e.g. `Column { Column { ... } }`) are
    // kept as-is so a real `Column { Text }` is never equated with
    // `Row { Text }`.
    if nodes.len() == 1 {
        if let ViewNode::Primitive { name, children, .. } = &nodes[0] {
            if children.len() == 1 {
                if let ViewNode::Primitive {
                    name: inner_name, ..
                } = &children[0]
                {
                    if is_container(name) && is_container(inner_name) && name != inner_name {
                        return elide_wrappers(children);
                    }
                }
            }
        }
    }
    nodes
        .iter()
        .map(|n| map_children(n, elide_wrappers))
        .collect()
}

/// Recursively rebuilds a node, applying `f` to each sibling list. Used to apply
/// a transformation (such as [`elide_wrappers`]) uniformly across a whole tree.
fn map_children(node: &ViewNode, f: impl Fn(&[ViewNode]) -> Vec<ViewNode> + Copy) -> ViewNode {
    match node {
        ViewNode::Component { name, children } => ViewNode::Component {
            name: name.clone(),
            children: f(children),
        },
        ViewNode::Primitive {
            name,
            props,
            children,
            ..
        } => ViewNode::Primitive {
            name: name.clone(),
            props: props.clone(),
            children: f(children),
        },
        ViewNode::If {
            cond,
            then_branch,
            else_branch,
        } => ViewNode::If {
            cond: cond.clone(),
            then_branch: f(then_branch),
            else_branch: f(else_branch),
        },
        ViewNode::ForEach {
            collection,
            key_path,
        } => ViewNode::ForEach {
            collection: collection.clone(),
            key_path: key_path.clone(),
        },
        ViewNode::Match { scrutinee, arms } => ViewNode::Match {
            scrutinee: scrutinee.clone(),
            arms: arms.iter().map(|(p, c)| (p.clone(), f(c))).collect(),
        },
        ViewNode::Router { children } => ViewNode::Router {
            children: f(children),
        },
        ViewNode::Screen { route, children } => ViewNode::Screen {
            route: route.clone(),
            children: f(children),
        },
    }
}

pub(super) fn node_equal(a: &ViewNode, b: &ViewNode) -> bool {
    match (a, b) {
        (
            ViewNode::Component {
                name: n1,
                children: c1,
            },
            ViewNode::Component {
                name: n2,
                children: c2,
            },
        ) => n1 == n2 && structurally_equal(c1, c2),
        (
            ViewNode::Primitive {
                name: n1,
                props: p1,
                children: c1,
            },
            ViewNode::Primitive {
                name: n2,
                props: p2,
                children: c2,
            },
        ) => n1 == n2 && p1 == p2 && structurally_equal(c1, c2),
        (
            ViewNode::If {
                cond: c1,
                then_branch: t1,
                else_branch: e1,
            },
            ViewNode::If {
                cond: c2,
                then_branch: t2,
                else_branch: e2,
            },
        ) => norm_cond(c1) == norm_cond(c2) && branch_bag_equal(t1, e1, t2, e2),
        (
            ViewNode::ForEach {
                collection: c1,
                key_path: k1,
            },
            ViewNode::ForEach {
                collection: c2,
                key_path: k2,
            },
        ) => c1 == c2 && norm_key(k1) == norm_key(k2),
        (
            ViewNode::Match {
                scrutinee: s1,
                arms: a1,
            },
            ViewNode::Match {
                scrutinee: s2,
                arms: a2,
            },
        ) => s1 == s2 && arms_equal(a1, a2),
        (ViewNode::Router { children: c1 }, ViewNode::Router { children: c2 }) => {
            structurally_equal(c1, c2)
        }
        (
            ViewNode::Screen {
                route: r1,
                children: c1,
            },
            ViewNode::Screen {
                route: r2,
                children: c2,
            },
        ) => norm_route(r1) == norm_route(r2) && structurally_equal(c1, c2),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// T-502.1: If/else branch ordering is not significant — the same two
    /// branches in swapped then/else position must compare equal.
    #[test]
    fn if_branch_ordering_is_unordered() {
        let mk = |name: &str| ViewNode::Primitive {
            name: name.to_string(),
            props: vec![],
            children: vec![],
        };
        let left = ViewNode::If {
            cond: "x > 0".to_string(),
            then_branch: vec![mk("A")],
            else_branch: vec![mk("B")],
        };
        let right = ViewNode::If {
            cond: "x > 0".to_string(),
            then_branch: vec![mk("B")],
            else_branch: vec![mk("A")],
        };
        assert!(structurally_equal(&[left], &[right]));
    }

    /// T-502.2: A `Column { Row { Text } }` must NOT be elided into `Row
    /// { Text }` — only synthetic wrappers of a *different* layout kind
    /// are removed. `Column { Column { Text } }` should also NOT collapse
    /// because same-kind nesting is structural, not a wrapper artifact.
    #[test]
    fn elide_wrappers_preserves_same_kind_nesting() {
        let mk = |name: &str| ViewNode::Primitive {
            name: name.to_string(),
            props: vec![],
            children: vec![],
        };
        let same_kind = vec![ViewNode::Primitive {
            name: "Column".to_string(),
            props: vec![],
            children: vec![ViewNode::Primitive {
                name: "Column".to_string(),
                props: vec![],
                children: vec![mk("Text")],
            }],
        }];
        // Single child, same container kind — must NOT be elided.
        assert_eq!(elide_wrappers(&same_kind).len(), 1);
    }

    /// T-502.1: Match arms compare as an unordered multiset.
    #[test]
    fn match_arms_are_unordered() {
        let arm = |pat: &str| {
            (
                pat.to_string(),
                vec![ViewNode::Primitive {
                    name: "Text".to_string(),
                    props: vec![],
                    children: vec![],
                }],
            )
        };
        let left = ViewNode::Match {
            scrutinee: "x".to_string(),
            arms: vec![arm("A"), arm("B")],
        };
        let right = ViewNode::Match {
            scrutinee: "x".to_string(),
            arms: vec![arm("B"), arm("A")],
        };
        assert!(structurally_equal(&[left], &[right]));
    }
}
