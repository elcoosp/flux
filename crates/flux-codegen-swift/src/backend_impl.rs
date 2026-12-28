//! The SwiftUI [`Backend`](flux_codegen_core::Backend) implementation (FLUX-047).
//!
//! Supplies only the syntax that differs from Kotlin: 1-space indentation, the
//! `(spacing: N)` container form, `UIImage(named:)` image binding, the
//! `NavigationStack` navigation API, the scalar spells, and the `struct …: View`
//! / `enum` header forms.
//!
//! FLUX-088 split: the implementation tracks the backend trait's
//! single-responsibility supertraits — one `impl` block per
//! [`BackendTypes`](flux_codegen_core::backend::BackendTypes),
//! [`BackendNavigation`](flux_codegen_core::backend::BackendNavigation),
//! [`BackendControlFlow`](flux_codegen_core::backend::BackendControlFlow),
//! [`BackendText`](flux_codegen_core::backend::BackendText) and the
//! emitter-coupled [`Backend`] hooks themselves. Each block still delegates to
//! the per-responsibility helper modules (`syntax`, `navigation`, `controls`,
//! `component`), so the emitted source is unchanged.

use std::collections::HashMap;

use flux_codegen_core::backend::{
    Backend, BackendControlFlow, BackendNavigation, BackendText, BackendTypes,
};
use flux_codegen_core::emitter::Emitter;
use flux_codegen_core::primitives::PrimitiveSpec;

/// The SwiftUI backend.
#[derive(Debug)]
pub struct Swift;

use flux_codegen_core::model::{ComponentMeta, native_type};
use flux_parser::{Expr, RecordDecl, TypeDecl};

mod component;
mod controls;
mod navigation;
mod syntax;

#[cfg(test)]
mod tests;

/// Native type spellings (scalar, record, collection, option).
impl BackendTypes for Swift {
    fn int_type() -> &'static str {
        "Int"
    }

    fn float_type() -> &'static str {
        "Double"
    }

    fn bool_type() -> &'static str {
        "Bool"
    }

    fn string_type() -> &'static str {
        "String"
    }

    fn unit_type() -> &'static str {
        "Void"
    }

    fn any_type() -> &'static str {
        "Any"
    }

    fn record_type(fields: &[String]) -> String {
        syntax::record_type(fields)
    }

    fn list_literal(elements: &[String]) -> String {
        syntax::list_literal(elements)
    }

    fn list_type(element: &str) -> String {
        syntax::list_type(element)
    }

    fn map_type(key: &str, value: &str) -> String {
        // Audit fix: `Map[K, V]` rendered as `Map<K, V>` — valid Kotlin but not
        // Swift, whose dictionary literal spelling is `[K: V]`.
        format!("[{key}: {value}]")
    }
}

/// Navigation syntax (NavigationStack destinations, route push).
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
        navigation::router_open(_start_destination)
    }

    fn router_destination_close() -> String {
        navigation::router_destination_close()
    }

    fn router_navigate_expr(target: &str) -> String {
        navigation::router_navigate_expr(target)
    }

    fn screen_open(route: &str) -> String {
        navigation::screen_open(route)
    }
}

/// Control-flow syntax (`if`, `ForEach`, key extraction, await).
impl BackendControlFlow for Swift {
    fn if_open(cond: &str) -> String {
        format!("if {cond} {{")
    }

    fn for_each_close() -> String {
        "}".to_owned()
    }

    fn for_each_open(collection: &str, key: &str, element: &str) -> String {
        navigation::for_each_open(collection, key, element)
    }

    fn key_extractor(key: &Expr) -> String {
        controls::key_extractor(key)
    }

    fn render_await(expr: &str) -> String {
        syntax::render_await(expr)
    }
}

/// Text syntax (interpolation punctuation, escaping).
impl BackendText for Swift {
    fn interp_open() -> &'static str {
        syntax::interp_open()
    }

    fn interp_close() -> &'static str {
        syntax::interp_close()
    }

    fn escape_text(s: &str) -> String {
        syntax::escape_text(s)
    }

    fn unsupported_placeholder() -> String {
        syntax::unsupported_placeholder()
    }
}

/// The emitter-coupled hooks plus the layout/primitive vocabulary.
impl Backend for Swift {
    const INDENT_UNIT: usize = 1;

    const CHILD_STEP: usize = 4;

    fn button_style(name: &str) -> &'static str {
        match name {
            "CupertinoButton" => ".buttonStyle(.bordered)",
            "MaterialButton" => ".buttonStyle(.borderedProminent)",
            _ => "",
        }
    }

    /// T-403.1: Swift `Toggle` uses an interactive `Binding(get:set:)` so the
    /// user can flip it, not a read-only `.constant()`.
    fn toggle_open(value: &str) -> String {
        let getter = format!("get: {{ {} }}", value);
        let setter = format!("set: {{ newValue in {} = newValue }}", value);
        format!("Toggle(isOn: Binding({}, {})) {{", getter, setter)
    }

    fn component_body_indent() -> usize {
        // `struct Name: View {` at 0, props/`@State` at 4, `var body:` at 4,
        // then body children at 2 spaces (level 2).
        2
    }

    fn emit_body_open(em: &mut Emitter<'_, Self>) {
        em.append_line("    var body: some View {");
    }

    fn emit_component_footer(em: &mut Emitter<'_, Self>) {
        em.append_line("    }");
        em.append_line("}");
    }

    fn emit_placeholder_component(em: &mut Emitter<'_, Self>, id: flux_syntax::NodeId) {
        em.append_line(&format!("struct FluxComponent_{id}: View {{"));
        em.append_line("    var body: some View {{ EmptyView() }}");
        em.append_line("}");
    }

    /// FLUX-077: keep the shared emitter's `struct` spelling for Swift. This
    /// used to live inline in `Emitter::emit_sum_types`, which hardcoded it
    /// for BOTH backends — Kotlin got `struct Name { let f: T }`, which does
    /// not compile. The field indent (4 spaces) matches the component
    /// header's prop lines.
    fn emit_record_type(em: &mut Emitter<'_, Self>, record: &RecordDecl) {
        let name = &record.name.name;
        let fields: Vec<String> = record
            .fields
            .iter()
            .map(|field| {
                let ty = native_type::<Self>(&field.ty, &HashMap::new());
                format!("let {}: {}", field.name.name, ty)
            })
            .collect();
        let fields_str = fields.join("\n    ");
        em.append_line(&format!("struct {name} {{\n    {fields_str}\n}}"));
    }

    fn container_spacing(gap: &str) -> String {
        controls::container_spacing(gap)
    }

    fn container_spacing_axis(gap: &str, _axis: &str) -> String {
        controls::container_spacing_axis(gap, _axis)
    }

    fn image_expr(value: &str) -> String {
        controls::image_expr(value)
    }

    fn button_open(name: &str, handler: &str) -> String {
        controls::button_open(name, handler)
    }

    fn text_field(value: &str, on_change: &str, placeholder: &str) -> String {
        controls::text_field(value, on_change, placeholder)
    }

    fn form_control(spec: &PrimitiveSpec, value: &str, on_change: &str) -> Option<String> {
        controls::form_control(spec, value, on_change)
    }

    fn animation_spec(curve: &str) -> String {
        controls::animation_spec(curve)
    }

    fn theme_extension(tokens: &[flux_codegen_core::primitives::DesignToken]) -> String {
        controls::theme_extension(tokens)
    }

    fn emit_component_header(
        em: &mut Emitter<'_, Self>,
        name: &str,
        generics: &str,
        meta: &ComponentMeta<'_>,
        subst: &HashMap<String, String>,
    ) {
        component::emit_component_header(em, name, generics, meta, subst)
    }

    fn emit_state_cell(
        em: &mut Emitter<'_, Self>,
        name: &str,
        ty: &str,
        init: &str,
        _subst: &HashMap<String, String>,
        router_start: Option<&str>,
    ) {
        component::emit_state_cell(em, name, ty, init, _subst, router_start)
    }

    fn emit_sum_type(em: &mut Emitter<'_, Self>, sum: &TypeDecl) {
        component::emit_sum_type(em, sum)
    }

    fn emit_match(em: &mut Emitter<'_, Self>, id: flux_syntax::NodeId, indent: usize) {
        component::emit_match(em, id, indent)
    }

    fn native_name(spec: &PrimitiveSpec) -> &'static str {
        syntax::native_name(spec)
    }

    fn prelude() -> &'static str {
        syntax::prelude()
    }
}
