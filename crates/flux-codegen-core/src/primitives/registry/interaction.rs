//! PRD-N interaction rows (FLUX-038/041/042/043): gestures, overlays, animation, and theming.
//!
//! Split verbatim from the original single `PRIMITIVES` table (FLUX-047);
//! see `crates/flux-codegen-core/src/primitives/registry.rs` for the
//! concatenation that restores the registry order.

use crate::primitives::{Presentation, PrimitiveKind, PrimitiveSpec};
use flux_syntax::NodeKind;

/// PRD-N interaction rows (FLUX-038/041/042/043): gestures, overlays, animation, and theming.
pub(crate) const INTERACTION_PRIMITIVES: &[PrimitiveSpec] = &[
    // --- FLUX-041 gestures (PRD-N family) ---
    // A `Gesture` wrapper carrying a `kind` (longPress/swipe/drag/pinch) + an
    // `onGesture` callback (reuses the onClick contract). Native hosts attach
    // the matching recognizer/modifier.
    PrimitiveSpec {
        flux_name: "Gesture",
        node_kind: NodeKind::Primitive,
        kind: PrimitiveKind::Container,
        kotlin_view: "Box",
        swift_view: "VStack",
        primary_prop: Some("kind"),
        handler_prop: Some("onGesture"),
        label_prop: None,
        presentation: None,
    },
    // --- FLUX-038 overlay container primitives (PRD-N family) ---
    // Each is an overlay surface that presents `content` above the current
    // scene. The `presentation` field is data the host consumes: a named
    // transition it maps to the native equivalent (`.sheet` / `.fullScreenCover`,
    // `ModalBottomSheet` / `AlertDialog`). Animation is never a wire frame — it is
    // the host's native transition. Host adapter wiring is deferred pending
    // ADR-0048 (iOS dev-tier convergence); the registry entry exists so codegen
    // and the type-checker prelude can name the primitive today.
    PrimitiveSpec {
        flux_name: "Sheet",
        node_kind: NodeKind::Primitive,
        kind: PrimitiveKind::Container,
        // Bottom-anchored sheet that slides up.
        kotlin_view: "ModalBottomSheet",
        swift_view: "Sheet",
        primary_prop: None,
        handler_prop: Some("onDismiss"),
        label_prop: None,
        presentation: Some(Presentation::Sheet),
    },
    PrimitiveSpec {
        flux_name: "Dialog",
        node_kind: NodeKind::Primitive,
        kind: PrimitiveKind::Container,
        // Modal dialog with a dimmed scrim. On Swift the canonical overlay is
        // `Alert`; on Kotlin it is `AlertDialog`. Neither collides with `Modal`'s
        // native tokens (`Dialog` / `FullScreenCover`), so the parity reducer maps
        // each overlay back to its own Flux surface unambiguously.
        kotlin_view: "AlertDialog",
        swift_view: "Alert",
        primary_prop: None,
        handler_prop: Some("onDismiss"),
        label_prop: None,
        presentation: Some(Presentation::Dialog),
    },
    PrimitiveSpec {
        flux_name: "Modal",
        node_kind: NodeKind::Primitive,
        kind: PrimitiveKind::Container,
        // Centered modal over a scrim; dismiss on tap-outside.
        kotlin_view: "Dialog",
        swift_view: "FullScreenCover",
        primary_prop: None,
        handler_prop: Some("onDismiss"),
        label_prop: None,
        presentation: Some(Presentation::Modal),
    },
    // --- FLUX-042 signal-graph animation primitive (PRD-N family) ---
    // Wraps a child subtree and drives a signal through a spring/timing curve.
    // The release backends emit the host-native `withAnimation(<spec>) { … }`
    // call (SwiftUI `withAnimation` / Compose `withAnimation`) wrapping the
    // children; the curve is data the host consumes, never animation frames on
    // the wire. Parity reduces both backends' `withAnimation` to the flux
    // surface name `Animate` (see `flux-parity` `normalize_view_name`).
    PrimitiveSpec {
        flux_name: "Animate",
        node_kind: NodeKind::Primitive,
        kind: PrimitiveKind::Animate,
        // SwiftUI `withAnimation(spec) { … }` wrapping the child subtree.
        kotlin_view: "withAnimation",
        swift_view: "withAnimation",
        primary_prop: Some("signal"),
        handler_prop: None,
        label_prop: None,
        presentation: None,
    },
    // --- FLUX-043 design-token theme primitive (PRD-N family) ---
    // Declares the design-token theme; codegen emits the token table into a
    // native theme extension on both backends (see `theme_tokens`). The node
    // itself is a thin container that applies the active theme to its children
    // (e.g. `MaterialTheme`/`ColorScheme`). It is a control-flow-free
    // container so the parity reducer keeps its children as a subtree.
    PrimitiveSpec {
        flux_name: "Theme",
        node_kind: NodeKind::Primitive,
        kind: PrimitiveKind::Container,
        kotlin_view: "MaterialTheme",
        swift_view: "FluxTheme",
        primary_prop: None,
        handler_prop: None,
        label_prop: None,
        presentation: None,
    },
];
