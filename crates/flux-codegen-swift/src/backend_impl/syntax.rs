//! Native spelling helpers for the Swift backend: scalar type names, the import prelude, text escaping, named arguments, list/interpolation forms, and the registry view-name lookup.

use flux_codegen_core::primitives::PrimitiveSpec;

pub(crate) fn record_type(fields: &[String]) -> String {
    format!("({})", fields.join(", "))
}

pub(crate) fn interp_open() -> &'static str {
    "\\("
}

pub(crate) fn interp_close() -> &'static str {
    ")"
}

pub(crate) fn list_literal(elements: &[String]) -> String {
    format!("[{}]", elements.join(", "))
}

pub(crate) fn render_await(expr: &str) -> String {
    // Swift: await verbatim inside async context
    format!("await {}", expr)
}

pub(crate) fn list_type(element: &str) -> String {
    format!("[{}]", element)
}

pub(crate) fn unsupported_placeholder() -> String {
    "0 /* unsupported */".to_owned()
}

pub(crate) fn native_name(spec: &PrimitiveSpec) -> &'static str {
    spec.swift_view
}

pub(crate) fn prelude() -> &'static str {
    "import SwiftUI\n"
}

pub(crate) fn escape_text(s: &str) -> String {
    // Swift metacharacters: backslash and double quote.
    let mut out = String::with_capacity(s.len() + 8);
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            other => out.push(other),
        }
    }
    out
}
