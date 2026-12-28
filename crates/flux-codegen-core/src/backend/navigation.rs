//! The navigation vocabulary of the [`Backend`](super::Backend) trait
//! (FLUX-047): the `Router`/`Screen` destination forms per native framework.
//!
//! Extracted from `backend.rs` under FLUX-088 so the trait file stays under
//! the AGENTS.md §1.2 300-line cap. These are pure syntax points — no emitter
//! access — so they form their own supertrait that `Backend` requires.

/// Navigation syntax: router open/close, screen destinations, route push.
///
/// The shared emitter's control-flow renderer
/// (`crate::emitter::control_flow`) calls these through the
/// [`Backend`](super::Backend) supertrait bound.
pub trait BackendNavigation {
    /// Whether Screen children are emitted AFTER `router_close` rather than
    /// between `router_open` and `router_close`. Swift emits destinations inside
    /// the `navigationDestination` modifier (after the stack closes); Kotlin emits
    /// destinations as `composable(...)` children inside `NavHost` (before close).
    const ROUTER_CHILDREN_AFTER_CLOSE: bool;

    /// How far a `Screen` body is indented relative to its `screen_open` line.
    /// Swift inlines the body at the same indent (0); Kotlin nests it one level.
    const SCREEN_BODY_STEP: usize;

    /// Opens a `Router` navigation container.
    /// Swift emits `NavigationStack { EmptyView() };` with a root content;
    /// Kotlin emits `NavHost(navController = ..., startDestination = ...) {`.
    #[must_use]
    fn router_open(start_destination: &str) -> String;

    /// Closes the body of a `Router` navigation container and optionally opens
    /// the destination binding.
    /// Swift emits `}.navigationDestination(for: String.self) { route in` —
    /// screens become destination cases inside this closure;
    /// Kotlin emits `}` (NavHost handles destinations via `composable`).
    #[must_use]
    fn router_close() -> String;

    /// Closes the destination binding closure opened by [`router_close`]
    /// (`}` for Swift). Called by the emitter after the last `screen_close`.
    /// Kotlin returns empty (NavHost closed in `router_close`).
    ///
    /// [`router_close`]: BackendNavigation::router_close
    #[must_use]
    fn router_destination_close() -> String;

    /// Native emission for `RouterNav.navigate("target")`: pushes the target route.
    /// Swift: `route.append("target")` (NavigationPath push); Kotlin:
    /// `navController.navigate("target")`.
    #[must_use]
    fn router_navigate_expr(target: &str) -> String;

    /// Renders a `Screen` destination's opening line(s) given its route string.
    /// The shared emitter emits the screen's children and [`screen_close`]
    /// afterwards. Swift emits a route-typed conditional (`if route == "name" {`).
    /// Kotlin opens a `composable(route) {` block.
    ///
    /// [`screen_close`]: BackendNavigation::screen_close
    #[must_use]
    fn screen_open(route: &str) -> String;

    /// The closing line for a `Screen` destination body (`}` for Kotlin, empty
    /// for the Swift conditional form, which needs no brace).
    #[must_use]
    fn screen_close() -> String;
}
