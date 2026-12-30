//! The single source of truth for the Flux capability surface (spec §24, Appendix E).
//!
//! Every capability's numeric id and method ids are declared exactly once here,
//! and every consumer of capability ids — the IR lower (`CALL_CAP` emission),
//! the dev-server Hello handshake, the native registry codegen, and the
//! capability conformance tests — resolves numeric ids from this table.
//! Framework ids are the small sequential manifest values: there is **no**
//! derived id scheme for them (a hash would silently diverge from the ids the
//! native registries are keyed on). User-authored escape-hatch wrappers
//! (FLUX-046) are the one exception: they live outside the manifest and derive
//! their ids from their names via [`derive_capability_id`] into the reserved
//! user band — a derivation every layer (server + both hosts) computes
//! identically, which is what keeps the wire bytes in agreement.
//!
//! The `stdlib/capabilities.flux` declarations must mirror this table's names;
//! `tests/capability_codegen_parity` fails if a native registry drifts from
//! `CAPABILITY_IDL`.

pub use derive::{USER_CAP_BASE, derive_capability_id, derive_method_id, is_satisfied};
pub use idl::{CAPABILITY_IDL, CapabilityIdl, MethodIdl};
pub use permission::{PermissionChecker, PermissionKind, required_permission};

mod derive;
mod idl;
mod permission;

#[cfg(test)]
mod tests;
