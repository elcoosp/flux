//! The type-spelling vocabulary of the [`Backend`](super::Backend) trait
//! (FLUX-047): native names for scalars, records, collections and optionality.
//!
//! Extracted from `backend.rs` under FLUX-088 so the trait file stays under
//! the AGENTS.md §1.2 300-line cap. These are pure syntax points — no emitter
//! access — so they form their own supertrait that `Backend` requires.

/// Native type spellings: scalars, records, collection and option types.
///
/// The shared emitter and `crate::model::native_type` call these through the
/// [`Backend`](super::Backend) supertrait bound.
pub trait BackendTypes {
    /// Native spelling of the `Int` scalar.
    #[must_use]
    fn int_type() -> &'static str;
    /// Native spelling of the `Float` scalar.
    #[must_use]
    fn float_type() -> &'static str;
    /// Native spelling of the `Bool` scalar.
    #[must_use]
    fn bool_type() -> &'static str;
    /// Native spelling of the `String` scalar.
    #[must_use]
    fn string_type() -> &'static str;
    /// Native spelling of the `Unit` scalar.
    #[must_use]
    fn unit_type() -> &'static str;
    /// Native spelling of an opaque/`Any` fallback type.
    #[must_use]
    fn any_type() -> &'static str;
    /// Wraps rendered record fields (`a: T, b: U`) into a record type spell.
    #[must_use]
    fn record_type(fields: &[String]) -> String;

    /// Wraps the rendered elements of a list literal into a collection
    /// expression (`listOf(a, b)` / `[a, b]`).
    #[must_use]
    fn list_literal(elements: &[String]) -> String;

    /// Renders the native spelling of the `List[T]` collection type
    /// (`List<T>` for Kotlin, `[T]` for Swift).
    #[must_use]
    fn list_type(element: &str) -> String {
        format!("List<{element}>")
    }

    /// Renders the native spelling of the `Option[T]` type. Both hosts spell
    /// optionality with a trailing `?` (`Int?`); the surface `Option[Int]`
    /// generic form is invalid in Swift and Kotlin alike, so this default is
    /// shared and no backend overrides it.
    #[must_use]
    fn option_type(inner: &str) -> String {
        format!("{inner}?")
    }

    /// Renders the native spelling of the `Map[K, V]` type (`Map<K, V>` for
    /// Kotlin, the dictionary literal `[K: V]` for Swift). The default is the
    /// generic angle-bracket form; Swift overrides it.
    #[must_use]
    fn map_type(key: &str, value: &str) -> String {
        format!("Map<{key}, {value}>")
    }
}
