//! Adapter-component name bindings of the checker prelude (Appendix B.3).
//!
//! The checker does not parse the stdlib sources, so every adapter component
//! source code may name must be seeded here as a zero-arity component
//! constructor (props are checked at the kit/codegen layer, not here).
//!
//! Split from `prelude.rs` (FLUX-087 size gate: the compo table outgrew the
//! 300-line §1.2 file cap); `WebHost` is seeded by FLUX-048.

use crate::env::{Binding, CtorKind, Env};

/// Seeds the adapter-component constructor names into `env`.
pub(crate) fn seed(env: &mut Env) {
    for comp in [
        "Column",
        "Row",
        "Text",
        "Button",
        "Image",
        "Router",
        // `RouterNav` is the navigation capability alias (cap 3, §3.4); it is a
        // capability name, not a component, but the type checker must resolve it
        // as an identifier so `RouterNav.navigate(...)` type-checks before the
        // lowerer lowers it to `CALL_CAP(3, 1)` (ADR-0027).
        "RouterNav",
        "Screen",
        "ForEach",
        "CupertinoButton",
        "MaterialButton",
        "TextInput",
        "Provider",
        "When",
        "Switch",
        // FLUX-037 layout primitives (PRD-N family).
        "Stack",
        "Grid",
        "Spacer",
        "SafeArea",
        // PRD-N `ScrollView` (FLUX-056).
        "ScrollView",
        // FLUX-040 form primitives (PRD-N family).
        "Switch",
        "Toggle",
        "Checkbox",
        "Slider",
        "Picker",
        "DatePicker",
        "TextArea",
        // FLUX-041 gestures (PRD-N family).
        "Gesture",
        // Roadmap §4 media & input: the vector icon primitive (FLUX-093).
        "Icon",
        // FLUX-038 overlay container primitives (PRD-N family). Host adapter
        // wiring is deferred (ADR-0048); the type-checker seeds them so source
        // can name them and codegen can emit their native surface.
        "Modal",
        "Sheet",
        "Dialog",
        // FLUX-042 signal-graph animation primitive (PRD-N family).
        "Animate",
        // FLUX-043 design-token theme primitive (PRD-N family).
        "Theme",
        // FLUX-048 WebView escape hatch: the `WebHost` leaf (native web
        // content, `src` prop + `onMessage` message-bridge callback).
        "WebHost",
    ] {
        env.insert(
            comp.to_owned(),
            Binding::Ctor(CtorKind::Component {
                params: Vec::new(),
                props: Vec::new(),
            }),
        );
    }
}
