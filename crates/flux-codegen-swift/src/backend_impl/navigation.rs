//! Navigation and collection logic for the Swift backend: the router open/close forms, `Screen` destinations, and the ForEach open shape.

use crate::backend_impl::Swift;
use flux_codegen_core::backend::BackendNavigation;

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

impl BackendNavigation for Swift {
    /// Swift inlines a `Screen` body at the same indent as its `// Screen`
    /// comment, so the body step is 0.
    const SCREEN_BODY_STEP: usize = 0;

    /// Swift renders destinations inside a `navigationDestination` modifier that
    /// follows the `NavigationStack` close-brace, so children are emitted after
    /// `router_close`.
    const ROUTER_CHILDREN_AFTER_CLOSE: bool = true;

    fn router_close() -> String {
        // Close the NavigationStack root view, then chain the destination
        // modifier that maps route strings to screen destinations.
        "}.navigationDestination(for: String.self) { route in".to_owned()
    }

    fn screen_close() -> String {
        // Close the screen conditional opened by screen_open.
        "}".to_owned()
    }

    fn router_open(_start_destination: &str) -> String {
        router_open(_start_destination)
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
