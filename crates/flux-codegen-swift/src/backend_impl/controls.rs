//! SwiftUI leaf-control and motion logic for the Swift backend: container spacing, image/button/text/toggle shapes, the `form_control` dispatcher, animation specs, and the theme extension.

use crate::backend_impl::Swift;
use flux_codegen_core::backend::Backend;
use flux_codegen_core::primitives::{IconSource, PrimitiveSpec};
use flux_parser::{Expr, ExprKind};

pub(crate) fn container_spacing(gap: &str) -> String {
    <Swift as Backend>::container_spacing_axis(gap, "vertical")
}

pub(crate) fn container_spacing_axis(gap: &str, _axis: &str) -> String {
    format!("(spacing: {gap})")
}

pub(crate) fn image_expr(value: &str) -> String {
    format!("Image(uiImage: UIImage(named: {value}) ?? UIImage())")
}

/// FLUX-093: SwiftUI's vector-symbol spelling. A resolved glyph emits the SF
/// Symbol string from the shared glyph table; a dynamic name re-emits the
/// expression (SF Symbols resolve at runtime and render blank rather than
/// crash on an unknown name — the degrade-to-default contract). The
/// accessibility `label` rides along as a modifier so the parity recognizer
/// still sees one `Image(systemName:)` view call.
pub(crate) fn icon_expr(source: IconSource<'_>, label: Option<&str>) -> String {
    let symbol = match source {
        IconSource::Literal(glyph) => format!("\"{}\"", glyph.swift),
        IconSource::Dynamic(expr) => expr.to_owned(),
    };
    let base = format!("Image(systemName: {symbol})");
    match label {
        Some(desc) => format!("{base}.accessibilityLabel({desc})"),
        None => base,
    }
}

pub(crate) fn button_open(name: &str, handler: &str) -> String {
    let _ = name;
    // FLUX-064: an async handler (one that `await`s a capability call) must
    // be wrapped in `Task { }` so the release path can suspend. `Task` is
    // part of the Swift concurrency runtime (no extra import needed).
    let inner = if handler.contains("await") {
        format!("Task {{ {handler} }}")
    } else {
        handler.to_owned()
    };
    format!("Button(action: {{ {inner} }}) {{")
}

pub(crate) fn text_field(value: &str, on_change: &str, placeholder: &str) -> String {
    // Audit fixes:
    //  * The handler body supplied by the user (`on_change`) was bound to
    //    `_on_change` and never used — every `TextInput`'s edit handler
    //    was silently dropped on iOS while Kotlin wired it (a real
    //    backend divergence). We now emit it as the Binding's setter.
    //  * The setter was `{ newValue in <value> = newValue }`, which
    //    produces invalid Swift when `<value>` is anything but a plain
    //    lvalue (e.g. `"" = newValue`, `count + 1 = newValue`). The
    //    handler body carries the actual state write (`count = v`), so
    //    the setter only needs to evaluate the handler — the LHS is
    //    inside it.
    let value = if value.is_empty() {
        "\"\"".to_owned()
    } else {
        value.to_owned()
    };
    let placeholder = if placeholder.is_empty() {
        "\"\"".to_owned()
    } else {
        placeholder.to_owned()
    };
    // Getter reads the controlled value; setter runs the user's handler
    // body (which writes the underlying signal — the controlled value
    // re-renders from the next state change). When no handler was
    // supplied, fall back to a no-op setter so the shape always compiles.
    let getter = format!("get: {{ {} }}", value);
    let setter = if on_change.is_empty() {
        "set: { _ in }".to_owned()
    } else {
        format!("set: {{ _ in {} }}", on_change)
    };
    format!(
        "TextField({placeholder}, text: Binding({}, {}))",
        getter, setter
    )
}

pub(crate) fn key_extractor(key: &Expr) -> String {
    if let ExprKind::Lambda { params, body } = &key.kind {
        if let Some(param) = params.first() {
            if let Some(flux_parser::BlockItem::Expr(inner)) = body.items.first() {
                if let ExprKind::Field { base, field } = &inner.kind {
                    if let ExprKind::Ident(base_id) = &base.kind {
                        if base_id.name == param.name.name {
                            return format!("\\.{field_name}", field_name = field.name);
                        }
                    }
                }
            }
        }
    }
    "\\.self".to_owned()
}

pub(crate) fn form_control(spec: &PrimitiveSpec, value: &str, on_change: &str) -> Option<String> {
    // SwiftUI form controls read/write a `Binding`; the emitter's generic
    // `{native}({value})` fallback produces `Toggle(v)` / `Slider(v)` /
    // `TextEditor(v)`, all of which are compile errors (SwiftUI expects a
    // `Binding`, not a value). Build the Binding from the declared state
    // expression and the Flux handler body (used as the setter). An empty
    // handler degrades to `.constant(value)` so the shape still compiles.
    let binding = if on_change.is_empty() {
        format!(".constant({value})")
    } else {
        format!("Binding(get: {{ {value} }}, set: {{ newValue in {on_change} }})")
    };
    match spec.flux_name {
        // `Switch`, `Checkbox` and `Toggle` all map to a SwiftUI
        // `Toggle(isOn:)`. `Toggle` used to have a dedicated emitter
        // branch that emitted `Toggle(isOn: Binding(get:set:)) { children }`
        // — SwiftUI's `Toggle` takes an optional *label* closure, so
        // emitting `{ children }` wrapped user content as the label
        // instead of the (empty) body. Routing through `form_control`
        // gives all three the correct `{ EmptyView() }` shape.
        "Switch" | "Checkbox" | "Toggle" => {
            Some(format!("Toggle(isOn: {binding}) {{ EmptyView() }}"))
        }
        "Slider" => Some(format!("Slider(value: {binding}, in: 0...1)")),
        "TextArea" => Some(format!("TextEditor(text: {binding})")),
        // Picker / DatePicker need collection/date state we do not
        // reconstruct; fall back to the legacy call so a future hook can
        // shape them without changing the emitter again.
        _ => None,
    }
}

pub(crate) fn animation_spec(curve: &str) -> String {
    // FLUX-042: map the Flux curve name onto a SwiftUI `Animation` value.
    // Named curves reduce to the standard `Animation.*` spellings; unknown
    // curves fall back to `.default` so the generated source always compiles.
    let trimmed = curve.trim().trim_matches('"');
    let spec = match trimmed {
        "spring" => "Animation.spring()",
        "easeIn" => "Animation.easeIn",
        "easeOut" => "Animation.easeOut",
        "easeInOut" => "Animation.easeInOut",
        "linear" => "Animation.linear",
        "bouncy" => "Animation.bouncy",
        "smooth" => "Animation.smooth",
        other => {
            // SECURITY: an unknown curve name is arbitrary user text. If
            // emitted verbatim it becomes a code-injection point in the
            // generated Swift (e.g. curve `"foo); evil()("`). Fall back to
            // `Animation.default` for every unknown curve — the Swift doc
            // for this function already promised this behavior; the code
            // did not match. (flux-codegen-swift has no `tracing`
            // dependency, so the fallback is silent; the compile-parse
            // test in the pipeline is the visible signal.)
            let _ = other;
            "Animation.default"
        }
    };
    format!("withAnimation({spec})")
}

pub(crate) fn theme_extension(tokens: &[flux_codegen_core::primitives::DesignToken]) -> String {
    // FLUX-043: a Swift `enum FluxTheme` exposing every token as a static
    // computed value, so components reference `FluxTheme.colorPrimary` by
    // name. Colors use the SwiftUI `Color` literal; spacing/typography use
    // the raw point/`CGFloat` value (no `.sp`/`.dp` unit in Swift).
    let mut out = String::from("enum FluxTheme {\n");
    // Build the cases from the table.
    let cases: Vec<String> = tokens
        .iter()
        .map(|t| match t.group {
            flux_codegen_core::primitives::TokenGroup::Color => {
                format!("static let {} = {}", t.name, t.swift)
            }
            _ => format!("static let {}: CGFloat = {}", t.name, t.swift),
        })
        .collect();
    for case in cases {
        out.push_str(&format!("    {case}\n"));
    }
    out.push_str("}\n");
    out
}
