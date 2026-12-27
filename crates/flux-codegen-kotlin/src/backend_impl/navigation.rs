//! Navigation and collection logic for the Kotlin backend: the router open/close forms, `Screen` destinations, and the ForEach open shape.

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
