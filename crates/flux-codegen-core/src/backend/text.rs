//! The text-embedding vocabulary of the [`Backend`](super::Backend) trait
//! (FLUX-047): string escaping, interpolation punctuation, named arguments.
//!
//! Extracted from `backend.rs` under FLUX-088 so the trait file stays under
//! the AGENTS.md §1.2 300-line cap. These are pure syntax points — no emitter
//! access — so they form their own supertrait that `Backend` requires.

/// Text syntax: string-literal escaping, interpolation punctuation, named
/// arguments, the unsupported-expr placeholder.
pub trait BackendText {
    /// The opening punctuation of a string interpolation (`${` for Kotlin,
    /// `\\(` for Swift). The closing `}` is shared.
    #[must_use]
    fn interp_open() -> &'static str;

    /// The closing punctuation of a string interpolation (`}` for Kotlin,
    /// `)` for Swift). Paired with [`interp_open`].
    ///
    /// [`interp_open`]: BackendText::interp_open
    #[must_use]
    fn interp_close() -> &'static str;

    /// Escapes user text for embedding inside a generated string literal.
    /// Each backend has different metacharacters: Swift needs `\` and `"`
    /// escaped; Kotlin needs those PLUS `$` (string templates). A silent
    /// non-escaping implementation produces non-compiling output (audit H21).
    #[must_use]
    fn escape_text(s: &str) -> String;

    /// Renders a named argument at a user-component call site: `name: value`
    /// in Swift, `name = value` in Kotlin. Kotlin *requires* `=` for named
    /// arguments; the shared emitter previously emitted `name: value` for
    /// both, so every user-component call with named args produced invalid
    /// Kotlin (see codegen CRITICAL: "named args rendered with `:` in Kotlin").
    ///
    /// The default implements the Swift spelling; Kotlin overrides to emit
    /// `=`. Only user-component call sites use this — built-in primitives
    /// shape their arguments through dedicated `Backend` hooks.
    #[must_use]
    fn named_arg(name: &str, value: &str) -> String {
        format!("{name}: {value}")
    }

    /// Renders the `unsupported expr` placeholder so generated code stays
    /// honest and parses (`/* unsupported expr */ 0` / `0 /* unsupported */`).
    #[must_use]
    fn unsupported_placeholder() -> String;
}
