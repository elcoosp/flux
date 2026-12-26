//! Unordered-bag comparators for `if`/`else` branches and `match` arms.
//!
//! T-502.1: branch ordering within an `if`/`else` (and arm ordering within a
//! `match`) is not significant across backends — the dev lowerer folds
//! `when … otherwise` into one node while the release codegen splits it into
//! native `if … else` / `if (…) … else`. The combined branch/ arm sets are
//! therefore compared as unordered multisets, with the position-independent
//! node equality supplied by the caller.

use crate::equivalence::compare::{elide_wrappers, node_equal, structurally_equal};
use crate::model::ViewNode;

/// Compares the combined branch contents of two `If` nodes as an unordered bag.
/// See the parent module docs for why `then`/`else` ordering is not significant.
pub(super) fn branch_bag_equal(
    t1: &[ViewNode],
    e1: &[ViewNode],
    t2: &[ViewNode],
    e2: &[ViewNode],
) -> bool {
    let left = elide_wrappers(t1)
        .into_iter()
        .chain(elide_wrappers(e1))
        .collect::<Vec<_>>();
    let right = elide_wrappers(t2)
        .into_iter()
        .chain(elide_wrappers(e2))
        .collect::<Vec<_>>();
    if left.len() != right.len() {
        return false;
    }
    // T-502.1: compare as an unordered multiset — branch ordering within an
    // if/else is not significant across backends.
    let mut matched = vec![false; right.len()];
    for l in &left {
        let found = (0..right.len()).find(|&i| !matched[i] && node_equal(l, &right[i]));
        match found {
            Some(i) => matched[i] = true,
            None => return false,
        }
    }
    true
}

/// Compares `match` arms as an unordered multiset of (pattern, body) pairs.
pub(super) fn arms_equal(a: &[(String, Vec<ViewNode>)], b: &[(String, Vec<ViewNode>)]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    // T-502.1: Match arms compare as an unordered multiset — branch ordering
    // within an if/else is not significant across backends.
    let mut matched = vec![false; b.len()];
    for (la, ca) in a {
        let found =
            (0..b.len()).find(|&i| !matched[i] && la == &b[i].0 && structurally_equal(ca, &b[i].1));
        match found {
            Some(i) => matched[i] = true,
            None => return false,
        }
    }
    true
}
