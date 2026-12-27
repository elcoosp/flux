//! Navigation and collection logic for the Swift backend: the router open/close forms, `Screen` destinations, and the ForEach open shape.

pub(crate) fn router_open(_start_destination: &str) -> String {
    // SwiftUI NavigationStack bound to the route path for programmatic
    // navigation. The destination modifier is chained by router_close.
    // Audit T-403.7: start_destination handled by NavigationStack path binding.
    "NavigationStack(path: $route) {".to_owned()
}

pub(crate) fn router_destination_close() -> String {
    // Close the navigationDestination closure.
    "}".to_owned()
}

pub(crate) fn router_navigate_expr(target: &str) -> String {
    // Push the target route onto the NavigationPath stack.
    // SwiftUI reads the appended String value via
    // `.navigationDestination(for: String.self)`.
    format!("route.append({target})")
}

pub(crate) fn screen_open(route: &str) -> String {
    // Emit a conditional that shows only the matching screen.
    // The route is already a quoted Swift string literal (e.g. "home").
    format!("if route == {route} {{")
}

pub(crate) fn for_each_open(collection: &str, key: &str, element: &str) -> String {
    format!("ForEach({collection}, id: {key}) {{ {element} in")
}
