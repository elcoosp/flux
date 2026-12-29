//! FLUX-088 slice gate: `crates/flux-codegen-core/src/backend.rs` is split into
//! single-responsibility modules (type spellings, navigation, control flow,
//! text) behind the [`Backend`] supertrait.
//!
//! Plan (docs/issues/FLUX-088-split-oversized-files.md, Solution): "split each
//! file into single-responsibility modules (no `mod.rs` — AGENTS.md §2.1)",
//! with AGENTS.md §1.2 "No files longer than 300 lines." as the cap the
//! FLUX-087 gate enforces, and "Functions must also stay ≤40 lines as a side
//! effect."
//!
//! This gate pins the slice's acceptance criterion end to end:
//! 1. `backend.rs` and every extracted module sit under the 300-line cap;
//! 2. `backend.rs` is no longer an active `ci-size-gate.allowlist` escape
//!    hatch — the fix is the split (the API-change split the allowlist entry
//!    itself anticipated), not the allowlist;
//! 3. the public seam is unchanged for callers: `flux_codegen_core::Backend`
//!    still names the one backend trait, the extracted vocabulary stays
//!    reachable as supertraits, and a backend implementing the full hierarchy
//!    drives the real `render_string` seam (escape + interpolation) with
//!    byte-identical output for both the Kotlin and Swift spellings.

use std::collections::HashMap;
use std::path::PathBuf;

use flux_codegen_core::backend::{
    Backend, BackendControlFlow, BackendNavigation, BackendText, BackendTypes,
};
use flux_codegen_core::expressions::render_string;
use flux_codegen_core::{Emitter, PrimitiveSpec, model::ComponentMeta, primitives::DesignToken};
use flux_parser::{Expr, ExprKind, Ident, RecordDecl, StrPart, TypeDecl};
use flux_syntax::{NodeId, Span};

fn repo_root() -> PathBuf {
    let mut p = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    p.push("..");
    p.push("..");
    p
}

fn allowlist() -> String {
    std::fs::read_to_string(repo_root().join("scripts").join("ci-size-gate.allowlist"))
        .expect("scripts/ci-size-gate.allowlist must exist")
}

fn is_allowlisted(path: &str) -> bool {
    allowlist()
        .lines()
        .any(|line| line.trim().eq_ignore_ascii_case(path))
}

fn text(text: &str) -> StrPart {
    StrPart::Text(text.to_owned())
}

fn interp_ident(name: &str) -> StrPart {
    StrPart::Interp(Expr {
        kind: ExprKind::Ident(Ident {
            name: name.to_owned(),
            span: Span::new(0, 0, 1),
        }),
        span: Span::new(0, 0, 1),
    })
}

fn line_count(rel: &str) -> usize {
    let path = repo_root().join(rel);
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("{rel} must exist in the flux-codegen-core crate: {e}"));
    text.lines().count()
}

/// FLUX-088 / AGENTS.md §1.2: after the split, the trait façade and every
/// extracted module sit under the same 300-line cap the FLUX-087 gate
/// enforces on every other non-allowlisted file.
#[test]
fn backend_split_modules_are_under_the_300_line_cap() {
    for rel in [
        "crates/flux-codegen-core/src/backend.rs",
        "crates/flux-codegen-core/src/backend/types.rs",
        "crates/flux-codegen-core/src/backend/navigation.rs",
        "crates/flux-codegen-core/src/backend/control_flow.rs",
        "crates/flux-codegen-core/src/backend/text.rs",
    ] {
        let lines = line_count(rel);
        assert!(
            lines <= 300,
            "FLUX-088 gate: {rel} still has {lines} lines (cap 300) — \
             split it into single-responsibility modules"
        );
    }
}

/// The allowlist flip side: the split must never be re-gated away through the
/// FLUX-087 escape hatch.
#[test]
fn backend_rs_is_not_allowlisted() {
    assert!(
        !is_allowlisted("crates/flux-codegen-core/src/backend.rs"),
        "FLUX-088 gate: backend.rs must not be an active ci-size-gate.allowlist \
         entry — the fix is the API-change split, not the allowlist"
    );
}

/// The module seam stays public: the crate-root re-export still names the one
/// backend trait, and the extracted vocabulary stays reachable as supertraits
/// (the extension points the two backend crates implement).
#[test]
fn backend_trait_hierarchy_still_exports_the_vocabulary() {
    const _: fn() -> &'static str = MockKotlin::int_type;
    const _: fn(&[String]) -> String = MockKotlin::record_type;
    const _: fn(&str) -> String = MockKotlin::router_open;
    const _: fn(&str) -> String = MockKotlin::if_open;
    const _: fn(&str) -> String = MockKotlin::escape_text;
    assert_eq!(MockKotlin::INDENT_UNIT, 4);
    assert_eq!(MockKotlin::CHILD_STEP, 1);
    const {
        assert!(
            <MockKotlin as BackendNavigation>::SCREEN_BODY_STEP == 1,
            "Kotlin nests a Screen body one level"
        );
        assert!(
            !<MockKotlin as BackendNavigation>::ROUTER_CHILDREN_AFTER_CLOSE,
            "Kotlin emits NavHost destinations before the close"
        );
    }
    assert_eq!(<MockSwift as BackendTypes>::int_type(), "Int");
    assert_eq!(<MockSwift as BackendText>::interp_open(), "\\(");
    assert_eq!(<MockKotlin as BackendText>::interp_open(), "${");
}

/// A mock backend implementing the full post-split hierarchy the way
/// `flux-codegen-kotlin` does (4-space units, `=` named args, `$` escaping).
struct MockKotlin;

impl BackendTypes for MockKotlin {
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
        format!("Pair<{}>", fields.join(", "))
    }
    fn list_literal(elements: &[String]) -> String {
        format!("listOf({})", elements.join(", "))
    }
}

impl BackendNavigation for MockKotlin {
    const ROUTER_CHILDREN_AFTER_CLOSE: bool = false;
    const SCREEN_BODY_STEP: usize = 1;
    fn router_open(start_destination: &str) -> String {
        format!("NavHost(startDestination = {start_destination}) {{")
    }
    fn router_close() -> String {
        "}".to_owned()
    }
    fn router_destination_close() -> String {
        String::new()
    }
    fn router_navigate_expr(target: &str) -> String {
        format!("navController.navigate({target})")
    }
    fn screen_open(route: &str) -> String {
        format!("composable({route}) {{")
    }
    fn screen_close() -> String {
        "}".to_owned()
    }
}

impl BackendControlFlow for MockKotlin {
    fn if_open(cond: &str) -> String {
        format!("if ({cond}) {{")
    }
    fn for_each_open(collection: &str, key: &str, element: &str) -> String {
        format!("items({collection}, key = {key}) {{ {element} ->")
    }
    fn for_each_close() -> String {
        "}".to_owned()
    }
    fn key_extractor(_key: &Expr) -> String {
        "{ it.id }".to_owned()
    }
    fn render_await(expr: &str) -> String {
        format!("{expr}.await()")
    }
}

impl BackendText for MockKotlin {
    fn interp_open() -> &'static str {
        "${"
    }
    fn interp_close() -> &'static str {
        "}"
    }
    fn escape_text(s: &str) -> String {
        s.replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace('$', "\\$")
    }
    fn named_arg(name: &str, value: &str) -> String {
        format!("{name} = {value}")
    }
    fn unsupported_placeholder() -> String {
        "0 /* unsupported */".to_owned()
    }
}

impl Backend for MockKotlin {
    const INDENT_UNIT: usize = 4;
    const CHILD_STEP: usize = 1;
    fn container_spacing(_gap: &str) -> String {
        String::new()
    }
    fn container_spacing_axis(_gap: &str, _axis: &str) -> String {
        String::new()
    }
    fn image_expr(_value: &str) -> String {
        String::new()
    }
    fn button_open(_name: &str, _handler: &str) -> String {
        String::new()
    }
    fn button_style(_name: &str) -> &'static str {
        ""
    }

    fn icon_expr(
        _source: flux_codegen_core::primitives::IconSource<'_>,
        _label: Option<&str>,
    ) -> String {
        String::new()
    }

    fn text_field(_value: &str, _on_change: &str, _placeholder: &str) -> String {
        String::new()
    }
    fn native_name(_spec: &PrimitiveSpec) -> &'static str {
        ""
    }
    fn animation_spec(_curve: &str) -> String {
        String::new()
    }
    fn theme_extension(_tokens: &[DesignToken]) -> String {
        String::new()
    }
    fn component_body_indent() -> usize {
        1
    }
    fn emit_component_header(
        _em: &mut Emitter<'_, Self>,
        _name: &str,
        _generics: &str,
        _meta: &ComponentMeta<'_>,
        _subst: &HashMap<String, String>,
    ) {
    }
    fn emit_body_open(_em: &mut Emitter<'_, Self>) {}
    fn emit_component_footer(_em: &mut Emitter<'_, Self>) {}
    fn emit_placeholder_component(_em: &mut Emitter<'_, Self>, _id: NodeId) {}
    fn emit_state_cell(
        _em: &mut Emitter<'_, Self>,
        _name: &str,
        _ty: &str,
        _init: &str,
        _subst: &HashMap<String, String>,
        _router_start: Option<&str>,
    ) {
    }
    fn emit_sum_type(_em: &mut Emitter<'_, Self>, _sum: &TypeDecl) {}
    fn emit_record_type(_em: &mut Emitter<'_, Self>, _record: &RecordDecl) {}
    fn emit_match(_em: &mut Emitter<'_, Self>, _id: NodeId, _indent: usize) {}
}

/// A mock backend implementing the post-split hierarchy the way
/// `flux-codegen-swift` does (1-space units, `:` named args, no `$` escaping).
struct MockSwift;

impl BackendTypes for MockSwift {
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
        format!("({})", fields.join(", "))
    }
    fn list_literal(elements: &[String]) -> String {
        format!("[{}]", elements.join(", "))
    }
}

impl BackendNavigation for MockSwift {
    const ROUTER_CHILDREN_AFTER_CLOSE: bool = true;
    const SCREEN_BODY_STEP: usize = 0;
    fn router_open(_start_destination: &str) -> String {
        "NavigationStack(path: $route) {".to_owned()
    }
    fn router_close() -> String {
        "}".to_owned()
    }
    fn router_destination_close() -> String {
        "}".to_owned()
    }
    fn router_navigate_expr(target: &str) -> String {
        format!("route.append({target})")
    }
    fn screen_open(route: &str) -> String {
        format!("if route == {route} {{")
    }
    fn screen_close() -> String {
        String::new()
    }
}

impl BackendControlFlow for MockSwift {
    fn if_open(cond: &str) -> String {
        format!("if {cond} {{")
    }
    fn for_each_open(collection: &str, key: &str, element: &str) -> String {
        format!("ForEach({collection}, id: {key}) {{ {element} in")
    }
    fn for_each_close() -> String {
        "}".to_owned()
    }
    fn key_extractor(_key: &Expr) -> String {
        "\\.id".to_owned()
    }
    fn render_await(expr: &str) -> String {
        format!("await {expr}")
    }
}

impl BackendText for MockSwift {
    fn interp_open() -> &'static str {
        "\\("
    }
    fn interp_close() -> &'static str {
        ")"
    }
    fn escape_text(s: &str) -> String {
        s.replace('\\', "\\\\").replace('"', "\\\"")
    }
    fn unsupported_placeholder() -> String {
        "/* unsupported expr */ 0".to_owned()
    }
}

impl Backend for MockSwift {
    const INDENT_UNIT: usize = 1;
    const CHILD_STEP: usize = 4;
    fn container_spacing(_gap: &str) -> String {
        String::new()
    }
    fn container_spacing_axis(_gap: &str, _axis: &str) -> String {
        String::new()
    }
    fn image_expr(_value: &str) -> String {
        String::new()
    }
    fn button_open(_name: &str, _handler: &str) -> String {
        String::new()
    }
    fn button_style(_name: &str) -> &'static str {
        ""
    }

    fn icon_expr(
        _source: flux_codegen_core::primitives::IconSource<'_>,
        _label: Option<&str>,
    ) -> String {
        String::new()
    }

    fn text_field(_value: &str, _on_change: &str, _placeholder: &str) -> String {
        String::new()
    }
    fn native_name(_spec: &PrimitiveSpec) -> &'static str {
        ""
    }
    fn animation_spec(_curve: &str) -> String {
        String::new()
    }
    fn theme_extension(_tokens: &[DesignToken]) -> String {
        String::new()
    }
    fn component_body_indent() -> usize {
        2
    }
    fn emit_component_header(
        _em: &mut Emitter<'_, Self>,
        _name: &str,
        _generics: &str,
        _meta: &ComponentMeta<'_>,
        _subst: &HashMap<String, String>,
    ) {
    }
    fn emit_body_open(_em: &mut Emitter<'_, Self>) {}
    fn emit_component_footer(_em: &mut Emitter<'_, Self>) {}
    fn emit_placeholder_component(_em: &mut Emitter<'_, Self>, _id: NodeId) {}
    fn emit_state_cell(
        _em: &mut Emitter<'_, Self>,
        _name: &str,
        _ty: &str,
        _init: &str,
        _subst: &HashMap<String, String>,
        _router_start: Option<&str>,
    ) {
    }
    fn emit_sum_type(_em: &mut Emitter<'_, Self>, _sum: &TypeDecl) {}
    fn emit_record_type(_em: &mut Emitter<'_, Self>, _record: &RecordDecl) {}
    fn emit_match(_em: &mut Emitter<'_, Self>, _id: NodeId, _indent: usize) {}
}

/// Behavior is unchanged through the real seam: `render_string` escapes via
/// [`BackendText::escape_text`] and interpolates via [`BackendText::interp_open`]
/// / [`BackendText::interp_close`], exactly the contract the shared emitter
/// drives. Kotlin additionally escapes `$`; Swift does not.
#[test]
fn render_string_seam_is_unchanged_through_the_split_trait() {
    let parts = vec![text("cost: "), interp_ident("total")];
    let kotlin = render_string::<MockKotlin>(&parts);
    let swift = render_string::<MockSwift>(&parts);
    assert_eq!(kotlin, "\"cost: ${total}\"");
    assert_eq!(swift, "\"cost: \\(total)\"");

    let quote = vec![text("say \"hi\" $5")];
    assert_eq!(
        render_string::<MockKotlin>(&quote),
        "\"say \\\"hi\\\" \\$5\""
    );
    assert_eq!(render_string::<MockSwift>(&quote), "\"say \\\"hi\\\" $5\"");
}
