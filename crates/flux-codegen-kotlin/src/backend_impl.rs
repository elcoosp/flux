//! The Kotlin/Compose [`Backend`](flux_codegen_core::Backend) implementation
//! (FLUX-047).
//!
//! Supplies only the syntax that differs from Swift: 4-space indentation, the
//! Compose `Arrangement.spacedBy` container spacing, `painterResource` image
//! binding, the `NavHost`/`composable` navigation API, the scalar spells, and
//! the `@Composable fun` / `sealed interface` header forms.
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

/// The Kotlin/Compose backend.
#[derive(Debug)]
pub struct Kotlin;

use flux_codegen_core::model::{ComponentMeta, native_type};
use flux_parser::{Expr, RecordDecl, TypeDecl};

mod component;
mod controls;
mod navigation;
mod syntax;

#[cfg(test)]
mod tests;

/// Native type spellings (scalar, record, collection, option).
impl BackendTypes for Kotlin {
    fn int_type() -> &'static str {
        "Int"
    }

    fn float_type() -> &'static str {
        "Double"
    }

    fn bool_type() -> &'static str {
        "Boolean"
    }

    fn string_type() -> &'static str {
        "String"
    }

    fn unit_type() -> &'static str {
        "Unit"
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
}

/// Navigation syntax (NavHost destinations, route push).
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
        navigation::router_open(start_destination)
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
impl BackendControlFlow for Kotlin {
    fn if_open(cond: &str) -> String {
        format!("if ({cond}) {{")
    }

    fn for_each_close() -> String {
        "}\n            }".to_owned()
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

/// Text syntax (interpolation punctuation, escaping, named args).
impl BackendText for Kotlin {
    fn interp_open() -> &'static str {
        syntax::interp_open()
    }

    fn interp_close() -> &'static str {
        syntax::interp_close()
    }

    fn escape_text(s: &str) -> String {
        syntax::escape_text(s)
    }

    fn named_arg(name: &str, value: &str) -> String {
        syntax::named_arg(name, value)
    }

    fn unsupported_placeholder() -> String {
        syntax::unsupported_placeholder()
    }
}

/// The emitter-coupled hooks plus the layout/primitive vocabulary.
impl Backend for Kotlin {
    const INDENT_UNIT: usize = 4;

    const CHILD_STEP: usize = 1;

    fn button_style(_name: &str) -> &'static str {
        ""
    }

    fn toggle_close() -> String {
        "}".to_string()
    }

    fn spacer() -> &'static str {
        "Spacer(\"\")"
    }

    fn component_body_indent() -> usize {
        // `@Composable fun Name(` then `) {` then `var …`/`body` at level 1.
        1
    }

    fn emit_body_open(em: &mut Emitter<'_, Self>) {
        // Kotlin's function body is already opened by `emit_component_header`.
        let _ = em;
    }

    fn emit_component_footer(em: &mut Emitter<'_, Self>) {
        em.append_line("}");
    }

    fn emit_placeholder_component(em: &mut Emitter<'_, Self>, id: flux_syntax::NodeId) {
        em.append_line(&format!("@Composable fun FluxComponent_{id}() {{ }}"));
    }

    /// FLUX-077: a first-class `record` declaration must emit a Kotlin `data
    /// class`. The shared emitter used to hardcode the Swift
    /// `struct Name { let f: T }` form for both backends, so every generated
    /// Kotlin file with a record failed to compile (`struct`/`let` are not
    /// Kotlin). The `val`-prefixed parameter list mirrors the `data class`
    /// variant shape in `emit_sum_type` below.
    fn emit_record_type(em: &mut Emitter<'_, Self>, record: &RecordDecl) {
        let name = &record.name.name;
        let params: Vec<String> = record
            .fields
            .iter()
            .map(|field| {
                let ty = native_type::<Self>(&field.ty, &HashMap::new());
                format!("val {}: {}", field.name.name, ty)
            })
            .collect();
        em.append_line(&format!("data class {name}({})", params.join(", ")));
    }

    fn container_spacing(gap: &str) -> String {
        controls::container_spacing(gap)
    }

    fn container_spacing_axis(gap: &str, axis: &str) -> String {
        controls::container_spacing_axis(gap, axis)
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

    fn toggle_open(value: &str) -> String {
        controls::toggle_open(value)
    }

    fn animation_spec(curve: &str) -> String {
        controls::animation_spec(curve)
    }

    fn emit_animate(
        em: &mut Emitter<'_, Self>,
        curve: &str,
        trailing: Option<&flux_parser::Block>,
        node_id: flux_syntax::NodeId,
        indent: usize,
    ) {
        controls::emit_animate(em, curve, trailing, node_id, indent)
    }

    fn theme_extension(tokens: &[flux_codegen_core::primitives::DesignToken]) -> String {
        controls::theme_extension(tokens)
    }

    fn form_control(spec: &PrimitiveSpec, value: &str, on_change: &str) -> Option<String> {
        controls::form_control(spec, value, on_change)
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
        _router_start: Option<&str>,
    ) {
        component::emit_state_cell(em, name, ty, init, _subst, _router_start)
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
