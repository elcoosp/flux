//! The language-neutral structural [`ViewNode`] model and the view-name
//! normalization contract shared by every parity verdict.
//!
//! [`normalize_view_name`] maps backend spellings (`VStack`, `MaterialButton`,
//! `ModalBottomSheet`, …) to the single Flux surface vocabulary so Swift and
//! Kotlin output compare equal, and [`is_container`] decides which normalized
//! views carry structural children in the release walk.

/// A single node in the language-neutral structural view tree.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub enum ViewNode {
    /// A top-level component (dev `Component` node, release `struct …: View` /
    /// `@Composable fun …`).
    Component {
        /// Surface component name (e.g. `HelloWorld`).
        name: String,
        /// Structural children.
        children: Vec<ViewNode>,
    },
    /// A leaf or container adapter view (`Text`, `Button`, `Column`, `VStack`,
    /// `Image`, `Row`, `HStack`, …), normalized to the Flux surface spelling.
    Primitive {
        /// Normalized Flux surface name.
        name: String,
        /// Trailing-block prop entries, keyed by name (currently unused for the
        /// lowered walk, retained for vocabulary parity with the AST reducer).
        props: Vec<(String, String)>,
        /// Structural children.
        children: Vec<ViewNode>,
    },
    /// A conditional (`if` or `when … otherwise`).
    If {
        /// The condition, in canonical form.
        cond: String,
        /// Then-branch children.
        then_branch: Vec<ViewNode>,
        /// Else/otherwise children (empty when absent).
        else_branch: Vec<ViewNode>,
    },
    /// A keyed collection repeater. The emitted body is intentionally empty in the
    /// MLP (keyed items are reconciled at runtime by the host, FLUX-014), so the
    /// lowered IR carries an empty splice and both backends render an empty
    /// wrapper — parity asserts the empty body in all three paths.
    ForEach {
        /// The collection expression, in canonical form.
        collection: String,
        /// The stable key extractor, in canonical form.
        key_path: String,
    },
    /// An algebraic-data-type match (`switch`/`when`), one arm per body.
    Match {
        /// The scrutinee expression, in canonical form.
        scrutinee: String,
        /// One entry per arm: its pattern label and its body children.
        arms: Vec<(String, Vec<ViewNode>)>,
    },
    /// A `Router` navigation container.
    Router {
        /// Destination screens.
        children: Vec<ViewNode>,
    },
    /// A `Screen` destination inside a `Router`.
    Screen {
        /// The route string.
        route: String,
        /// Screen body children.
        children: Vec<ViewNode>,
    },
}

impl ViewNode {
    /// Returns the human-readable kind label, used in diagnostics.
    #[must_use]
    pub fn kind_label(&self) -> &'static str {
        match self {
            ViewNode::Component { .. } => "Component",
            ViewNode::Primitive { .. } => "Primitive",
            ViewNode::If { .. } => "If",
            ViewNode::ForEach { .. } => "ForEach",
            ViewNode::Match { .. } => "Match",
            ViewNode::Router { .. } => "Router",
            ViewNode::Screen { .. } => "Screen",
        }
    }
}

/// Normalizes a backend/codegen view name to the common Flux surface spelling so
/// Swift `VStack` and Kotlin `Column` compare equal.
#[must_use]
pub fn normalize_view_name(name: &str) -> String {
    // Audit fix (theme #1: two sources of truth): this table used to be a
    // strict subset of the parity crate's — the release walker dropped
    // children of `Grid`/`SafeArea`/`Modal`/`Sheet`/`Dialog` and never
    // reduced `TextField`→`TextInput`, `Switch`→`Toggle`, etc. This is
    // now the canonical superset; `flux_parity::reduce` re-exports it.
    match name {
        "VStack" => "Column",
        "HStack" => "Row",
        "CupertinoButton" | "MaterialButton" => "Button",
        "TextField" => "TextInput",
        "ModalBottomSheet" => "Sheet",
        "AlertDialog" => "Dialog",
        "Alert" => "Dialog",
        "Dialog" => "Modal",
        "FullScreenCover" => "Modal",
        "Sheet" => "Sheet",
        "withAnimation" | "AnimatedContent" => "Animate",
        "MaterialTheme" | "FluxTheme" => "Theme",
        "ZStack" => "Stack",
        "Box" => "Stack",
        "LazyVerticalGrid" => "Grid",
        "Scaffold" => "SafeArea",
        "Switch" => "Toggle",
        other => other,
    }
    .to_owned()
}

/// Returns `true` for layout adapters that carry real structural children.
#[must_use]
pub fn is_container(name: &str) -> bool {
    // Audit fix (theme #1): extended to match the parity crate's container
    // set. Missing `Grid`/`SafeArea`/`Modal`/`Sheet`/`Dialog` in the release
    // walker caused it to *drop* their children silently, diverging from
    // what the dev path showed.
    //
    // FLUX-036 showcase fix: the wrapper primitives `Gesture` (FLUX-041 —
    // "A wrapper that attaches one gesture recognizer to its child subtree")
    // and `Animate` (FLUX-042 — "Motion wrapper — `content` children supplied
    // by callers") are registered as `PrimitiveKind::Container` and their
    // backends emit the child subtree inside the wrapper call, but they were
    // missing here — so the dev reducer and both recognizers dropped the
    // wrapped subtree while the release walker kept it. The gallery showcase
    // exposed the drop on the dev path (a Gesture/Animate child vanished from
    // the headless shadow tree).
    matches!(
        name,
        "Column"
            | "Row"
            | "VStack"
            | "HStack"
            | "ZStack"
            | "Stack"
            | "Grid"
            | "SafeArea"
            | "Provider"
            | "Modal"
            | "Sheet"
            | "Dialog"
            | "ScrollView"
            | "Gesture"
            | "Animate"
    )
}
