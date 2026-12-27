//! The primitive spec registry — the single source of truth (FLUX-047).
//!
//! Keeping this in one place (rather than two duplicated `match` arms in
//! `emit_primitive`) is the core of the data-driven codegen refactor (FLUX-047).
//! `flux_types::prelude` must register every name listed here; the parity test
//! enforces it.
//!
//! The rows are grouped by product family (`core`, PRD-N layout, PRD-N form,
//! PRD-N interaction) so each file stays within the §1.2 300-line cap. The
//! concatenation below preserves the original registry order exactly, so
//! [`all()`] and every name lookup behave identically to the pre-split single
//! table.

mod core;
mod form;
mod interaction;
mod layout;

use super::PrimitiveSpec;
use std::sync::OnceLock;

/// Every registered primitive spec, in registry order.
pub(crate) fn all() -> &'static [PrimitiveSpec] {
    static ALL: OnceLock<Vec<PrimitiveSpec>> = OnceLock::new();
    ALL.get_or_init(|| {
        [
            core::CORE_PRIMITIVES,
            layout::LAYOUT_PRIMITIVES,
            form::FORM_PRIMITIVES,
            interaction::INTERACTION_PRIMITIVES,
        ]
        .concat()
    })
}
