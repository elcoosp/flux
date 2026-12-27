//! PRD-N layout rows (FLUX-037/FLUX-056): z-order, grid, spacer, safe area, and scroll viewport primitives.
//!
//! Split verbatim from the original single `PRIMITIVES` table (FLUX-047);
//! see `crates/flux-codegen-core/src/primitives/registry.rs` for the
//! concatenation that restores the registry order.

use crate::primitives::{PrimitiveKind, PrimitiveSpec};
use flux_syntax::NodeKind;

/// PRD-N layout rows (FLUX-037/FLUX-056): z-order, grid, spacer, safe area, and scroll viewport primitives.
pub(crate) const LAYOUT_PRIMITIVES: &[PrimitiveSpec] = &[
    // --- FLUX-037 layout primitives (PRD-N family) ---
    PrimitiveSpec {
        flux_name: "Stack",
        node_kind: NodeKind::Primitive,
        kind: PrimitiveKind::Container,
        // Z-order overlay container.
        kotlin_view: "Box",
        swift_view: "ZStack",
        primary_prop: None,
        handler_prop: None,
        label_prop: None,
        presentation: None,
    },
    PrimitiveSpec {
        flux_name: "Grid",
        node_kind: NodeKind::Primitive,
        kind: PrimitiveKind::Container,
        kotlin_view: "LazyVerticalGrid",
        swift_view: "Grid",
        primary_prop: None,
        handler_prop: None,
        label_prop: None,
        presentation: None,
    },
    PrimitiveSpec {
        flux_name: "Spacer",
        node_kind: NodeKind::Primitive,
        kind: PrimitiveKind::Leaf,
        kotlin_view: "Spacer",
        swift_view: "Spacer",
        primary_prop: None,
        handler_prop: None,
        label_prop: None,
        presentation: None,
    },
    PrimitiveSpec {
        flux_name: "SafeArea",
        node_kind: NodeKind::Primitive,
        kind: PrimitiveKind::Container,
        // Insets the content within the platform safe area.
        kotlin_view: "Scaffold",
        swift_view: "SafeArea",
        primary_prop: None,
        handler_prop: None,
        label_prop: None,
        presentation: None,
    },
    // --- PRD-N `ScrollView` (FLUX-056) ---
    // A scrollable viewport for a single scrollable child subtree. The
    // `orientation` prop selects the scroll axis (`"vertical"` / `"horizontal"`,
    // defaults to `"vertical"`); the host renders a native scroll view of that
    // axis carrying the children. Both backends emit the platform scroll
    // container (`ScrollView` on Kotlin, `ScrollView` on Swift); the dev adapter
    // kits map it to the equivalent Android `verticalScroll`/`horizontalScroll`
    // Compose modifier and iOS `UIScrollView`.
    PrimitiveSpec {
        flux_name: "ScrollView",
        node_kind: NodeKind::Primitive,
        kind: PrimitiveKind::Container,
        kotlin_view: "ScrollView",
        swift_view: "ScrollView",
        primary_prop: None,
        handler_prop: None,
        label_prop: None,
        presentation: None,
    },
];
