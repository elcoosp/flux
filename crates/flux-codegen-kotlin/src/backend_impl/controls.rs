//! Compose leaf-control and motion logic for the Kotlin backend: container spacing, image/button/text/toggle shapes, the `form_control` dispatcher, animation specs, and the theme extension.

use crate::backend_impl::Kotlin;
use flux_codegen_core::backend::Backend;
use flux_codegen_core::emitter::Emitter;
use flux_codegen_core::primitives::{IconSource, PrimitiveSpec};
use flux_parser::{Expr, ExprKind};

pub(crate) fn container_spacing(gap: &str) -> String {
    // Audit D5/T-403.3: delegate to axis-aware implementation (default vertical).
    Kotlin::container_spacing_axis(gap, "vertical")
}

pub(crate) fn container_spacing_axis(gap: &str, axis: &str) -> String {
    // Audit T-403.3 + fix: Compose `Row` has `horizontalArrangement` and
    // `verticalAlignment`; `horizontalAlignment` is a `Column` parameter
    // and does not exist on `Row`, so the old code emitted a compile
    // error for every `Row(gap: …)`. The column form was correct; the
    // row form was wrong.
    if axis == "horizontal" {
        format!(
            "(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy({gap}.dp))"
        )
    } else {
        format!(
            "(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy({gap}.dp))"
        )
    }
}

pub(crate) fn image_expr(value: &str) -> String {
    format!("Image(painter = painterResource({value}), contentDescription = null)")
}

/// FLUX-093: Compose's own `Icon(imageVector:)` composable, driven by the
/// material-icons-core vector the shared glyph table resolved. A dynamic name
/// expression degrades to the static default vector (material icons are
/// compile-time values — the comment documents the degrade for the reader, the
/// way the unknown-animation-curve fallback does on the Swift side). The
/// accessibility `label` rides along as `contentDescription`.
pub(crate) fn icon_expr(source: IconSource<'_>, label: Option<&str>) -> String {
    let vector = match source {
        IconSource::Literal(glyph) => glyph.kotlin.to_owned(),
        IconSource::Dynamic(_) => {
            // Material icons are compile-time vectors; a runtime name cannot be
            // mapped, so degrade to the table default (Appendix F).
            flux_codegen_core::primitives::default_glyph()
                .kotlin
                .to_owned()
        }
    };
    let description = label.unwrap_or("null");
    format!("Icon(imageVector = {vector}, contentDescription = {description})")
}

pub(crate) fn button_open(name: &str, handler: &str) -> String {
    // FLUX-064: an async handler (one that `await`s a capability call) must
    // be wrapped in a coroutine so the release path can suspend without
    // blocking the UI thread. A sync handler stays a plain `() -> Unit`.
    let inner = if handler.contains("await") {
        format!("GlobalScope.launch {{ {handler} }}")
    } else {
        handler.to_owned()
    };
    match name {
        "CupertinoButton" => {
            format!("Button(onClick = {{ {inner} }}, shape = RoundedCornerShape(12.dp)) {{")
        }
        _ => format!("Button(onClick = {{ {inner} }}) {{"),
    }
}

pub(crate) fn text_field(value: &str, on_change: &str, placeholder: &str) -> String {
    // The placeholder is already a quoted Kotlin string literal (e.g. `"name"`)
    // from the AST; do not double-quote it. When empty, emit `""`.
    let value = if value.is_empty() {
        "\"\"".to_owned()
    } else {
        value.to_owned()
    };
    let on_change = if on_change.is_empty() {
        "{}".to_owned()
    } else {
        on_change.to_owned()
    };
    if placeholder.is_empty() {
        format!("TextField(value = {value}, onValueChange = {{ {on_change} }})")
    } else {
        format!(
            "TextField(value = {value}, onValueChange = {{ {on_change} }}, placeholder = {{ {placeholder} }})"
        )
    }
}

pub(crate) fn toggle_open(value: &str) -> String {
    // Kotlin uses Switch with checked + onCheckedChange
    format!("Switch(checked = {value}, onCheckedChange = {{ {value} = it }}) {{")
}

pub(crate) fn key_extractor(key: &Expr) -> String {
    if let ExprKind::Lambda { params, body } = &key.kind {
        if let Some(param) = params.first() {
            if let Some(flux_parser::BlockItem::Expr(inner)) = body.items.first() {
                if let ExprKind::Field { base, field } = &inner.kind {
                    if let ExprKind::Ident(base_id) = &base.kind {
                        if base_id.name == param.name.name {
                            return format!("{{ it.{} }}", field.name);
                        }
                    }
                }
            }
        }
    }
    // Round-16: `null` is Kotlin's positional-identity key. It compiles
    // for ANY element type (including an unbounded `T`, whose upper bound
    // is `Any?`), whereas the identity lambda `{ it }` requires
    // `T: Any`. The Swift emitter's equivalent is `\.self`; both are
    // normalized to the same canonical token by the parity recognizers
    // (`swift_views::normalize_key` / `kotlin_views::normalize_key`), so
    // structural parity still holds.
    "null".to_owned()
}

pub(crate) fn animation_spec(curve: &str) -> String {
    // FLUX-042: map the Flux curve name onto a Compose `AnimationSpec`.
    // Returns a bare spec (no `withAnimation` wrapper — Kotlin has no
    // `withAnimation`); the `emit_animate` hook wraps it in
    // `animateFloatAsState(…)`.
    let trimmed = curve.trim().trim_matches('"');
    match trimmed {
        "spring" => "spring()".to_owned(),
        "bouncy" => "spring(dampingRatio = 0.5f)".to_owned(),
        "smooth" => "tween(300)".to_owned(),
        "easeIn" => "tween(easing = FastOutLinearInEasing)".to_owned(),
        "easeOut" => "tween(easing = LinearOutSlowInEasing)".to_owned(),
        "easeInOut" => "tween(easing = FastOutSlowInEasing)".to_owned(),
        "linear" => "tween(easing = LinearEasing)".to_owned(),
        other => {
            // SECURITY: an unknown curve name is arbitrary user text. The
            // old code spliced it verbatim into the generated Kotlin
            // (`animationSpec = {other}`), a code-injection point — e.g.
            // curve `"0f); evil()("` terminated the call early. The Swift
            // backend falls back to `Animation.default` for the same
            // reason; mirror it with the safe `tween()` default (which
            // also covers the empty-curve case the old arm handled).
            let _ = other;
            "tween()".to_owned()
        }
    }
}

pub(crate) fn emit_animate(
    em: &mut Emitter<'_, Kotlin>,
    curve: &str,
    trailing: Option<&flux_parser::Block>,
    node_id: flux_syntax::NodeId,
    indent: usize,
) {
    // T-402.3: Kotlin emits `animateFloatAsState` as a state cell, not
    // `withAnimation(…)`. The val declaration lives at `indent`; children
    // follow inside an `AnimatedContent(…)` wrapper so the composable
    // scope is valid and the parity recognizer can fold both backends
    // to the common `Animate` name.
    let spec = Kotlin::animation_spec(curve);
    em.line(
        indent,
        &format!("val anim = animateFloatAsState(targetValue = 0f, animationSpec = {spec})"),
    );
    em.line(indent, "AnimatedContent(targetState = anim) {");
    em.emit_trailing_or_children(trailing, node_id, indent + Kotlin::CHILD_STEP);
    em.line(indent, "}");
}

pub(crate) fn theme_extension(tokens: &[flux_codegen_core::primitives::DesignToken]) -> String {
    // FLUX-043: a Kotlin `object FluxTheme` exposing every token as a
    // property, so components reference `FluxTheme.colorPrimary` by name.
    // Colors use the Compose `Color(...)` literal; spacing uses `.dp`;
    // typography uses `.sp`.
    let mut out = String::from("object FluxTheme {\n");
    for tok in tokens {
        let value = match tok.group {
            flux_codegen_core::primitives::TokenGroup::Color => {
                format!("    val {} = {}\n", tok.name, tok.kotlin)
            }
            flux_codegen_core::primitives::TokenGroup::Spacing => {
                format!("    val {} = {}\n", tok.name, tok.kotlin)
            }
            flux_codegen_core::primitives::TokenGroup::Typography => {
                format!("    val {} = {}\n", tok.name, tok.kotlin)
            }
        };
        out.push_str(&value);
    }
    out.push_str("}\n");
    out
}

pub(crate) fn form_control(spec: &PrimitiveSpec, value: &str, on_change: &str) -> Option<String> {
    // Compose form controls take named arguments; the emitter's generic
    // `{native}({value})` fallback is a Kotlin compile error for every
    // one of these primitives. An empty handler becomes a no-op lambda
    // (`{}`) so the shape always compiles.
    let handler = if on_change.is_empty() {
        "{}"
    } else {
        on_change
    };
    match spec.flux_name {
        "Switch" => Some(format!(
            "Switch(checked = {value}, onCheckedChange = {{ {handler} }})"
        )),
        // FLUX-077 `Toggle` shares the Compose `Switch` shape (the Kotlin
        // kit's ToggleAdapter also maps to a `UISwitch`/`Switch` control).
        // Routing through `form_control` removes the previous dedicated
        // emitter branch that emitted an invalid trailing content lambda
        // and used the raw `value` expression as the setter's LHS.
        "Toggle" => Some(format!(
            "Switch(checked = {value}, onCheckedChange = {{ {handler} }})"
        )),
        "Checkbox" => Some(format!(
            "Checkbox(checked = {value}, onCheckedChange = {{ {handler} }})"
        )),
        "Slider" => Some(format!(
            "Slider(value = {value}, onValueChange = {{ {handler} }})"
        )),
        "TextArea" => Some(format!(
            "OutlinedTextField(value = {value}, onValueChange = {{ {handler} }}, singleLine = false)"
        )),
        // `Picker` / `DatePicker` need option lists and date state we do
        // not reconstruct here; fall back to the legacy bare call so a
        // future hook can supply the real shape without a second
        // branching path in the emitter.
        _ => None,
    }
}
