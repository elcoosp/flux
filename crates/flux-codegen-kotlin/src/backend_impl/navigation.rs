//! Navigation and collection logic for the Kotlin backend: the router open/close forms, `Screen` destinations, and the ForEach open shape.

use crate::backend_impl::Kotlin;
use flux_codegen_core::backend::BackendNavigation;

pub(crate) fn router_open(start_destination: &str) -> String {
    // Declare a navController variable so that `RouterNav.navigate(target)`
    // (rendered by router_navigate_expr) can call navController.navigate.
    format!(
        "val navController = rememberNavController()\n    NavHost(\n        navController = navController,\n        startDestination = {}\n    ) {{",
        start_destination
    )
}

pub(crate) fn router_destination_close() -> String {
    // Kotlin's NavHost closes in `router_close`; no separate destination
    // closure to close (NavHost handles destinations via `composable`).
    String::new()
}

pub(crate) fn router_navigate_expr(target: &str) -> String {
    // Kotlin's NavHost uses a NavController for programmatic navigation.
    format!("navController.navigate({target})")
}

pub(crate) fn screen_open(route: &str) -> String {
    format!("composable({route}) {{")
}

pub(crate) fn for_each_open(collection: &str, key: &str, element: &str) -> String {
    // ForEach bodies must be inside a LazyListScope — wrap in LazyColumn
    // (audit H22: items() was emitted directly, only valid in LazyListScope).
    format!("LazyColumn {{\n                items({collection}, key = {key}) {{ {element} ->")
}

impl BackendNavigation for Kotlin {
    /// Kotlin nests a `Screen` body one level inside its `composable(...) {`.
    const SCREEN_BODY_STEP: usize = 1;

    /// Kotlin's NavHost destinations are embedded as children inside the
    /// NavHost brace, not after a separate destination modifier.
    const ROUTER_CHILDREN_AFTER_CLOSE: bool = false;

    fn router_close() -> String {
        "}".to_owned()
    }

    fn screen_close() -> String {
        "}".to_owned()
    }

    fn router_open(start_destination: &str) -> String {
        router_open(start_destination)
    }

    fn router_destination_close() -> String {
        router_destination_close()
    }

    fn router_navigate_expr(target: &str) -> String {
        router_navigate_expr(target)
    }

    fn screen_open(route: &str) -> String {
        screen_open(route)
    }
}
