//! The backend abstraction that decouples the shared structural emitter from
//! each native language's syntax (FLUX-047).
//!
//! The traversal logic in [`crate::emitter`] (primitives, `if`/`when`,
//! `ForEach`, `Router`, `Screen`, algebraic `match`) is identical across Kotlin
//! and Swift. Only a handful of syntax points differ — indentation width,
//! container spacing, image resource binding, the navigation API, the `Screen`
//! destination form, the scalar/collection spellings, and the component/sum-type
//! header forms. Those are pulled out into this trait so the two backends supply
//! them and the shared emitter stays free of `if swift { … }` branches.
//!
//! The trait is an associated-const + associated-fn vehicle (no per-node state
//! needed). Component/sum-type hooks take `&mut Emitter<Self>` so they can write
//! into the shared output buffer through the emitter's `line`/`push_raw` helpers.
//!
//! FLUX-088 split: the pure-syntax vocabulary lives in single-responsibility
//! supertraits — [`BackendTypes`] (scalar/collection spells),
//! [`BackendNavigation`] (router/screen forms), [`BackendControlFlow`]
//! (conditionals/iteration/await) and [`BackendText`] (escaping/interpolation)
//! — while the emitter-coupled hooks (everything that takes
//! `&mut Emitter<Self>`, plus the layout/primitive vocabulary) stay here.
//! `Backend` requires all of them, so implementors keep supplying one coherent
//! syntax table and callers keep using the one trait name.

use std::collections::HashMap;

use flux_parser::{Block, RecordDecl, TypeDecl};

use crate::emitter::Emitter;
use crate::model::ComponentMeta;
use crate::primitives::{IconSource, PrimitiveSpec};

mod control_flow;
mod navigation;
mod text;
mod types;

pub use control_flow::BackendControlFlow;
pub use navigation::BackendNavigation;
pub use text::BackendText;
pub use types::BackendTypes;

/// A codegen backend: the per-language syntax the shared emitter needs.
///
/// The pure-syntax vocabulary is split into supertraits (FLUX-088): the
/// [`BackendTypes`], [`BackendNavigation`], [`BackendControlFlow`] and
/// [`BackendText`] hooks below; the hooks here are the emitter-coupled ones
/// (they take `&mut Emitter<Self>`) plus the layout/primitive spellings that
/// carry no safe default for both hosts.
pub trait Backend: BackendTypes + BackendNavigation + BackendControlFlow + BackendText {
    /// Spaces of indentation per logical nesting level (Kotlin 4, Swift 1).
    const INDENT_UNIT: usize;

    /// How far child content is indented relative to a container open line.
    /// Kotlin emits children one level in (`+1` unit); Swift emits them four
    /// spaces in (`+4` spaces = `+4` units because its unit is 1).
    const CHILD_STEP: usize;

    /// Renders the trailing arguments of a layout container given its `gap`
    /// prop value (e.g. `(spacing: 8)` for Swift, the longer Compose
    /// `Arrangement` form for Kotlin). Empty string when there is no gap.
    #[must_use]
    fn container_spacing(gap: &str) -> String;

    /// Renders axis-aware spacing for a layout container.
    /// `axis` is `"horizontal"` for Row, `"vertical"` for Column.
    /// Swift: `(spacing: gap)`. Kotlin: `(horizontalArrangement|verticalArrangement = Arrangement.spacedBy(gap.dp))`.
    #[must_use]
    fn container_spacing_axis(gap: &str, axis: &str) -> String;

    /// Renders the body of an `Image(primary)` call: the resource binding.
    /// Kotlin: `painter = painterResource(value), contentDescription = null`.
    /// Swift: `uiImage: UIImage(named: value) ?? UIImage()`.
    #[must_use]
    fn image_expr(value: &str) -> String;

    /// Renders a `Button` open line given the primitive name and the rendered
    /// handler body. The label is emitted separately as a `Text(...)` child; only
    /// the opening (and the handler lambda, plus any platform style) differ per
    /// backend and per button style (`Button` / `CupertinoButton` / `MaterialButton`).
    #[must_use]
    fn button_open(name: &str, handler: &str) -> String;

    /// A trailing style modifier appended after a `Button`'s label block
    /// (e.g. Swift `.buttonStyle(.borderedProminent)`). Empty for backends whose
    /// style is already part of [`Backend::button_open`]. Emitting it *after* the closing
    /// `}` keeps the parity recognizer from mistaking the label block for a
    /// sibling child.
    #[must_use]
    fn button_style(name: &str) -> &'static str;

    /// Renders a `TextField` leaf given its bound value, `onValueChange` handler,
    /// and placeholder. When `value`/`on_change` are empty, sensible defaults are
    /// emitted so the view still compiles.
    #[must_use]
    fn text_field(value: &str, on_change: &str, placeholder: &str) -> String;

    /// Renders an `Icon` leaf (FLUX-093, roadmap §4 media & input) from the
    /// codegen-resolved glyph and the rendered `label` (accessibility
    /// description) prop, when present.
    ///
    /// `source` is [`IconSource::Literal`] when the shared glyph table resolved
    /// the platform-agnostic name, [`IconSource::Dynamic`] when the name is a
    /// runtime expression (a signal read): the Swift backend re-emits the
    /// expression (SF Symbols resolve at runtime), the Kotlin backend degrades
    /// to the static default vector (material icons are compile-time values).
    #[must_use]
    fn icon_expr(source: IconSource<'_>, label: Option<&str>) -> String;

    /// Renders a `Toggle` open line given the bound value (e.g. `Toggle(isOn: $v)`).
    #[must_use]
    fn toggle_open(value: &str) -> String {
        format!("Toggle(isOn: .constant({value})) {{")
    }

    /// Renders a `Toggle` close line (`}`).
    #[must_use]
    fn toggle_close() -> String {
        "}".to_string()
    }

    /// Renders a `Spacer` leaf (e.g. `Spacer()` for SwiftUI, `Spacer("")` for Compose).
    #[must_use]
    fn spacer() -> &'static str {
        "Spacer()"
    }

    /// Maps a Flux primitive's native name for this backend (reads the
    /// [`PrimitiveSpec`] table).
    #[must_use]
    fn native_name(spec: &PrimitiveSpec) -> &'static str;

    /// Renders the animation-curve spec literal for an `Animate` wrapper
    /// (FLUX-042). `curve` is the `Animate` node's `curve` prop value rendered
    /// as a Flux expression (e.g. `"easeInOut"` / `"spring"`); the backend maps
    /// it onto the host-native curve spelling. SwiftUI: `withAnimation(.easeInOut)`
    /// / `.spring()`; Compose: `tween(easing = …)` (a bare `AnimationSpec`, no
    /// `withAnimation` wrapper — Kotlin has no `withAnimation`). The signal the
    /// animation drives is data the host consumes; this returns only the spec
    /// that wraps the child subtree (Swift) or feeds `animate*AsState` (Kotlin).
    #[must_use]
    fn animation_spec(curve: &str) -> String;

    /// Emits an `Animate` primitive (FLUX-042). The shared emitter calls this
    /// instead of inlining `animation_spec + { children }` so each backend can
    /// choose its own native animation shape.
    ///
    /// Default (Swift): `withAnimation(spec) { <children> }`.
    /// Kotlin: declares `val anim = animateFloatAsState(…)` then wraps children
    /// in a `Box { }` so the val has a valid composable scope — no
    /// `withAnimation(` in the output.
    fn emit_animate(
        em: &mut Emitter<'_, Self>,
        curve: &str,
        trailing: Option<&Block>,
        node_id: flux_syntax::NodeId,
        indent: usize,
    ) where
        Self: Sized,
    {
        let spec = Self::animation_spec(curve);
        em.line(indent, &format!("{spec} {{"));
        em.emit_trailing_or_children(trailing, node_id, indent + Self::CHILD_STEP);
        em.line(indent, "}");
    }

    /// Emits the native design-token theme extension (FLUX-043) covering every
    /// token in `tokens`. The extension is a top-level declaration the generated
    /// module ships once so components reference tokens by name rather than
    /// per-component literals. Returns the full native source for the extension.
    #[must_use]
    fn theme_extension(tokens: &[crate::primitives::DesignToken]) -> String;

    // ----- Component / sum-type header hooks (write into the emitter) -----

    /// The indentation level at which a component body's children are emitted.
    #[must_use]
    fn component_body_indent() -> usize
    where
        Self: Sized;

    /// Emits the component declaration header up to and including the props
    /// (for Kotlin also the `) {` open; for Swift just `struct …: View {`).
    /// `subst` maps generic parameters to their concrete arguments for a
    /// specialised monomorphisation (so `initial: T` renders `initial: Int`).
    fn emit_component_header(
        em: &mut Emitter<'_, Self>,
        name: &str,
        generics: &str,
        meta: &ComponentMeta<'_>,
        subst: &HashMap<String, String>,
    ) where
        Self: Sized;

    /// Emits the `body` opening line (Swift `var body: some View {`; a no-op
    /// for Kotlin, whose header already opened the function body).
    fn emit_body_open(em: &mut Emitter<'_, Self>)
    where
        Self: Sized;

    /// Emits the component footer (closing brace(s)).
    fn emit_component_footer(em: &mut Emitter<'_, Self>)
    where
        Self: Sized;

    /// Emits a placeholder component when no AST declaration is available.
    fn emit_placeholder_component(em: &mut Emitter<'_, Self>, id: flux_syntax::NodeId)
    where
        Self: Sized;

    /// Emits one state-cell declaration (`var … by remember` / `@State private var`).
    ///
    /// `subst` maps generic parameters to their concrete arguments.
    ///
    /// `router_start` is `Some(route)` when the enclosing component body
    /// contains a `Router` primitive, and the string is the router's start
    /// destination (its `initialRouteName`, or `"home"` when the prop is
    /// absent). `None` for components with no Router. Swift uses this to
    /// redirect a state literally named `route` into a `NavigationPath`
    /// *seeded* with the start destination (T-403.7); Kotlin ignores it.
    fn emit_state_cell(
        em: &mut Emitter<'_, Self>,
        name: &str,
        ty: &str,
        init: &str,
        subst: &HashMap<String, String>,
        router_start: Option<&str>,
    ) where
        Self: Sized;

    /// Emits one algebraic data type as a native `sealed`/`enum` declaration.
    fn emit_sum_type(em: &mut Emitter<'_, Self>, sum: &TypeDecl)
    where
        Self: Sized;

    /// Emits one `record` (product type) declaration as a native product type.
    /// The spellings diverge (`struct Name { let f: T }` in Swift vs
    /// `data class Name(val f: T, …)` in Kotlin), so — like
    /// [`emit_sum_type`](Backend::emit_sum_type) — this is a required hook: the
    /// shared emitter used to hardcode the Swift `struct` form for BOTH
    /// backends, splicing invalid Swift syntax into every generated Kotlin
    /// file that declared a record.
    fn emit_record_type(em: &mut Emitter<'_, Self>, record: &RecordDecl)
    where
        Self: Sized;

    /// Emits a `match` over an algebraic data type. The `when`/`switch` syntax
    /// and per-variant binding form differ per backend.
    fn emit_match(em: &mut Emitter<'_, Self>, id: flux_syntax::NodeId, indent: usize)
    where
        Self: Sized;

    /// Source code emitted at the very top of the generated file before any
    /// other declaration (e.g. `import` statements, package declarations).
    /// Defaults to the empty string so backends that need no header are not
    /// forced to implement it.
    #[must_use]
    fn prelude() -> &'static str {
        ""
    }

    /// Renders a form-family primitive (`Switch`, `Toggle`, `Checkbox`,
    /// `Slider`, `Picker`, `DatePicker`, `TextArea`) with its real platform
    /// shape. The shared emitter's generic `{native}({value})` fallback is
    /// **not valid** Kotlin (Compose controls require named `checked=` /
    /// `onCheckedChange=` args) or SwiftUI (which requires a `Binding`), so
    /// every form primitive compiled to broken native code before this hook
    /// existed.
    ///
    /// The default returns `None` — the emitter falls back to the legacy bare
    /// call shape, which is what third-party / unsupported backends will
    /// continue to see. Backends whose language has a real form primitive
    /// (`Kotlin`, `Swift`) override this per family member.
    ///
    /// `value` is the rendered primary-prop expression (e.g. `count`), and
    /// `on_change` is the rendered handler body statements (empty when no
    /// handler was supplied — the backend must emit a valid no-op in that
    /// case rather than a syntax hole).
    #[must_use]
    fn form_control(spec: &PrimitiveSpec, value: &str, on_change: &str) -> Option<String> {
        let _ = (spec, value, on_change);
        None
    }
}
