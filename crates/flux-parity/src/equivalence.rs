//! Structural-equivalence relation for [`ViewNode`] trees.
//!
//! Reduces faithful-but-textually-different shapes (condition whitespace, route
//! quotes, synthetic layout wrappers, `if`/`when` branch ordering) so that the
//! dev-path AST tree and the two release-path codegen trees compare equal.
//!
//! Split into single-responsibility modules (FLUX-088 slice 5):
//!
//! * [`compare`] — the structural relation itself: node-by-node equality,
//!   unordered branch/arm bags and the synthetic-layout-wrapper elision.
//! * [`normalize`] — the scalar normalizers the comparison keys on: condition
//!   text, ForEach key paths and route literals.

mod bag;
mod compare;
mod normalize;

pub(crate) use compare::structurally_equal;
