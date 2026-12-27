//! PRD-N form rows (FLUX-040): value+onChange controls (Switch, Toggle, Checkbox, Slider, Picker, DatePicker, TextArea).
//!
//! Split verbatim from the original single `PRIMITIVES` table (FLUX-047);
//! see `crates/flux-codegen-core/src/primitives/registry.rs` for the
//! concatenation that restores the registry order.

use crate::primitives::{PrimitiveKind, PrimitiveSpec};
use flux_syntax::NodeKind;

/// PRD-N form rows (FLUX-040): value+onChange controls (Switch, Toggle, Checkbox, Slider, Picker, DatePicker, TextArea).
pub(crate) const FORM_PRIMITIVES: &[PrimitiveSpec] = &[
    // --- FLUX-040 form primitives (PRD-N family) ---
    // Each carries a `value` signal + `onChange` callback (same contract as
    // `TextField`). Native hosts map these registry names to their platform
    // controls.
    PrimitiveSpec {
        flux_name: "Switch",
        node_kind: NodeKind::Primitive,
        kind: PrimitiveKind::Leaf,
        kotlin_view: "Switch",
        swift_view: "Toggle",
        primary_prop: Some("value"),
        handler_prop: Some("onChange"),
        label_prop: None,
        presentation: None,
    },
    PrimitiveSpec {
        flux_name: "Toggle",
        node_kind: NodeKind::Primitive,
        kind: PrimitiveKind::Leaf,
        // FLUX-077 two-state data-driven control. Mirrors the dev `ToggleAdapter`
        // contract exactly: `value` + `onValueChange` (the `Toggle` comp emits
        // `onValueChange`, distinct from `Switch`'s `onChange` — see
        // `adapters/ui-kotlin/.../ToggleAdapter.kt` and `SwitchAdapter.kt`).
        kotlin_view: "Toggle",
        swift_view: "Toggle",
        primary_prop: Some("value"),
        handler_prop: Some("onValueChange"),
        label_prop: None,
        presentation: None,
    },
    PrimitiveSpec {
        flux_name: "Checkbox",
        node_kind: NodeKind::Primitive,
        kind: PrimitiveKind::Leaf,
        kotlin_view: "Checkbox",
        swift_view: "Toggle",
        primary_prop: Some("value"),
        handler_prop: Some("onChange"),
        label_prop: None,
        presentation: None,
    },
    PrimitiveSpec {
        flux_name: "Slider",
        node_kind: NodeKind::Primitive,
        kind: PrimitiveKind::Leaf,
        kotlin_view: "Slider",
        swift_view: "Slider",
        primary_prop: Some("value"),
        handler_prop: Some("onChange"),
        label_prop: None,
        presentation: None,
    },
    PrimitiveSpec {
        flux_name: "Picker",
        node_kind: NodeKind::Primitive,
        kind: PrimitiveKind::Leaf,
        kotlin_view: "DropdownMenu",
        swift_view: "Picker",
        primary_prop: Some("value"),
        handler_prop: Some("onChange"),
        label_prop: None,
        presentation: None,
    },
    PrimitiveSpec {
        flux_name: "DatePicker",
        node_kind: NodeKind::Primitive,
        kind: PrimitiveKind::Leaf,
        kotlin_view: "DatePickerDialog",
        swift_view: "DatePicker",
        primary_prop: Some("value"),
        handler_prop: Some("onChange"),
        label_prop: None,
        presentation: None,
    },
    PrimitiveSpec {
        flux_name: "TextArea",
        node_kind: NodeKind::Primitive,
        kind: PrimitiveKind::Leaf,
        kotlin_view: "TextField",
        swift_view: "TextEditor",
        primary_prop: Some("value"),
        handler_prop: Some("onChange"),
        label_prop: None,
        presentation: None,
    },
];
