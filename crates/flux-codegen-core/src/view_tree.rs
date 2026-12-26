//! Structural view-tree model shared by the release codegen and the parity
//! harness (roadmap Phase 4).
//!
//! [`ViewNode`] is the language-neutral structural model both codegen backends'
//! emitted source and the dev-path surface AST reduce to. [`view_tree`] walks the
//! lowered reactive arena (with the ADR-0027 node-ID
//! [`Bridge`](crate::bridge::Bridge)) and produces that tree directly — so parity
//! compares the *same* vocabulary the codegen consumed, deterministically,
//! without re-parsing generated Swift/Kotlin text.
//!
//! Only the facts that must match between dev and release are retained: the view
//! graph, control flow (`if`/`when`/`ForEach`/`match`), and canonical condition /
//! collection / key / prop-value text. `VStack` vs `Column` and `\(x)` vs `${x}`
//! are normalized away by the backends themselves, so no cosmetic drift can
//! produce a false divergence.
//!
//! The walk is split into single-responsibility family modules (FLUX-088), all
//! reachable through this facade:
//!
//! * `node` — the [`ViewNode`] model + the name-normalization/container
//!   contract every parity verdict leans on;
//! * `build` — the lowered-arena walk (components, primitives, control flow);
//! * `render` — canonical, backend-agnostic expression rendering.

mod build;
mod node;
mod render;

pub use build::view_tree;
pub use node::{ViewNode, is_container, normalize_view_name};
