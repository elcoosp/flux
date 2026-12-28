//! The control-flow vocabulary of the [`Backend`](super::Backend) trait
//! (FLUX-047): conditionals, collection iteration and await.
//!
//! Extracted from `backend.rs` under FLUX-088 so the trait file stays under
//! the AGENTS.md §1.2 300-line cap. These are pure syntax points — no emitter
//! access — so they form their own supertrait that `Backend` requires.

use flux_parser::Expr;

/// Control-flow syntax: `if` open, `ForEach` open/close, key extraction, await.
pub trait BackendControlFlow {
    /// Renders the opening of an `if`/`when` block given the rendered condition.
    /// Differs per backend (`if ({cond}) {` / `if {cond} {`).
    #[must_use]
    fn if_open(cond: &str) -> String;

    /// Renders the opening line of a `ForEach` collection view given its
    /// rendered collection, key-extractor fragment, and element name. Differs per
    /// backend (`ForEach(c, id: k) { e in` / `items(c, key = k) { e ->`).
    #[must_use]
    fn for_each_open(collection: &str, key: &str, element: &str) -> String;

    /// Renders the closing line of a `ForEach` collection view (`}`).
    #[must_use]
    fn for_each_close() -> String;

    /// The `key`-extractor fragment for a `ForEach` collection (`{ it.id }` /
    /// `\.id`).
    #[must_use]
    fn key_extractor(key: &Expr) -> String;

    /// Renders an `await expr` statement for this backend.
    /// Swift: `await expr` (verbatim inside async context).
    /// Kotlin: `expr.await()` inside a coroutine.
    #[must_use]
    fn render_await(expr: &str) -> String;
}
