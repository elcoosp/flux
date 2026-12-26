//! Swift view-tree parsers: recovers individual [`ViewNode`] subtrees from
//! emitted SwiftUI source (after the component/`body` wrapper has been stripped).
//!
//! These helpers are invoked by [`super::parse_body`] while walking a component's
//! `body` block. They are private to the Swift recognizer.
//!
//! Split into single-responsibility modules (FLUX-088 slice 5):
//!
//! * [`control`] — the control-form parsers (`if`/`else` with route-conditional
//!   screen selection, `ForEach`, `NavigationStack`/router, screen comments).
//! * [`views`] — the view-expression parser and the named-argument (`prop`)
//!   extractor it shares with the Kotlin recognizer.

mod control;
mod views;

pub(crate) use control::{parse_for_each, parse_if, parse_navigation_stack, parse_screen_comment};
pub(crate) use views::{extract_swift_props, parse_view};
