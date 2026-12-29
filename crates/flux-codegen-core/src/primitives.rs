//! The single source of truth for Flux primitive components (FLUX-047).
//!
//! Every built-in adapter/primitive the type checker seeds in
//! `flux_types::prelude` (`Column`, `Row`, `Text`, `Button`, `Image`, `Router`,
//! `Screen`, `ForEach`, `CupertinoButton`, `MaterialButton`, `TextField`,
//! `Provider`, `When`, `Switch`) is described exactly once here. The Kotlin and
//! Swift codegen backends derive their emitters from this table through the
//! [`Backend`](crate::backend::Backend) trait, so adding a primitive is a
//! one-line edit to the registry — not a touch to two duplicated `match`
//! statements.
//!
//! The shape mirrors the project's existing capability registry
//! (`flux_types::capabilities::CAPABILITY_IDL`): one declarative table, two
//! backends reading it. A parity test
//! (`registry_covers_every_prelude_primitive` in the `parity` module) fails if
//! the registry ever drifts from what the prelude registers, so the two cannot
//! silently diverge.
//!
//! Submodules: [`tokens`] holds the design-token table (FLUX-043),
//! [`icons`] the icon-glyph table (FLUX-093), [`registry`] the primitive spec
//! tables, and [`adapters`] the dev-host adapter wiring (FLUX-078).

use flux_syntax::NodeKind;

mod adapters;
mod icons;
mod registry;
mod tokens;

pub use adapters::HostAdapterSpec;
pub use icons::{IconGlyph, IconSource, default_glyph, icon_glyph, resolve_icon_glyph};
pub use tokens::{DesignToken, TokenGroup, theme_tokens};

/// The kind of a Flux primitive: how the structural emitter treats it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrimitiveKind {
    /// A layout container that wraps child nodes (`Column`, `Row`).
    Container,
    /// A leaf view carrying a primary value (`Text`, `Image`).
    Leaf,
    /// A navigation container (`Router`); rendered by the backend's nav API.
    Router,
    /// A navigation destination (`Screen`); rendered by the backend's nav API.
    Screen,
    /// An interactive leaf (`Button` and its style aliases).
    Button,
    /// An editor leaf (`TextField`): a native editable text field bound to a
    /// `text`/`onChange` (Kotlin) or `text:`/`onEditingChanged:` (Swift) pair,
    /// with an optional `placeholder`.
    TextField,
    /// A built-in primitive the release backends emit as a bare call (no special
    /// shaping yet): `When`, `Switch`. These are control-flow forms that lower to
    /// `NodeKind::If`/`NodeKind::Match` and are emitted structurally by
    /// `emit_if`/`emit_match`, so they never reach `emit_primitive` as a primitive
    /// call; the registry entry exists only so the registry covers every prelude
    /// name and the parity guard stays honest.
    Other,
    /// A signal-graph animation wrapper (FLUX-042): drives a signal through a
    /// spring/timing curve. The release backends emit the host-native
    /// `withAnimation(<spec>) { … }` call (SwiftUI `withAnimation` /
    /// Compose `withAnimation`) wrapping the child subtree; the curve is data the
    /// host consumes, never animation frames on the wire. Parity reduces both
    /// backends' `withAnimation` to the flux surface name `Animate`.
    Animate,
}

/// Declarative metadata for one Flux primitive, shared by both backends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PrimitiveSpec {
    /// The Flux surface name as written in source (and registered in the
    /// prelude). Matched against the call callee by the structural emitter.
    pub flux_name: &'static str,
    /// The lowered [`NodeKind`] family this primitive lowers into. Primitive
    /// calls lower under [`NodeKind::Primitive`]; control-flow / navigation
    /// forms lower under their own dedicated kinds.
    pub node_kind: NodeKind,
    /// The primitive category, driving shared emission logic.
    pub kind: PrimitiveKind,
    /// The native view name on the Kotlin backend (e.g. `Column` for `Column`).
    /// Backends select between this and [`Self::swift_view`] via
    /// [`Backend::native_name`](crate::Backend::native_name).
    pub kotlin_view: &'static str,
    /// The native view name on the Swift backend.
    pub swift_view: &'static str,
    /// The prop whose value is the view's primary argument (`text`, `url`).
    pub primary_prop: Option<&'static str>,
    /// The prop naming the tap/click handler (`onClick`, `onTap`).
    pub handler_prop: Option<&'static str>,
    /// The prop naming the button's label (`text`).
    pub label_prop: Option<&'static str>,
    /// The presentation/transition contract for overlay containers
    /// (`Modal`/`Sheet`/`Dialog`, FLUX-038). `None` for non-overlay primitives.
    /// This is **data the host consumes** — a named transition it maps to the
    /// native equivalent (`.sheet`/`.fullScreenCover`, `ModalBottomSheet`,
    /// `AlertDialog`) — never a wire animation frame. The codegen emits it as a
    /// code comment documenting the intended presentation; the host adapter kit
    /// resolves the actual native surface (host wiring is gated on ADR-0048).
    pub presentation: Option<Presentation>,
}

/// The named transition an overlay container maps to on each host.
///
/// Mirrors the FLUX-038 design: animation is specified as a named transition the
/// host maps to its native equivalent, not as frame-by-frame wire data.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Presentation {
    /// Full-screen centered dialog with a dimmed scrim (e.g. iOS
    /// `.fullScreenCover`, Compose `AlertDialog` / `Dialog`).
    Dialog,
    /// Bottom-anchored sheet that slides up (iOS `.sheet`, Compose
    /// `ModalBottomSheet`).
    Sheet,
    /// Centered modal over a scrim, dismissal by tap-outside (iOS
    /// `.presentationDetents`-free `fullScreenCover`, Compose `Dialog`).
    Modal,
}

impl PrimitiveSpec {
    /// Looks up a primitive by its Flux surface name.
    #[must_use]
    pub(crate) fn by_name(name: &str) -> Option<&'static PrimitiveSpec> {
        registry::all().iter().find(|p| p.flux_name == name)
    }

    /// The surface prop names this primitive exposes, in registry order.
    ///
    /// Built from the declared `primary_prop` / `handler_prop` / `label_prop`
    /// fields so the set can never drift from what the emitters actually read.
    /// This is the authoritative prop-name list consumed by the LSP completion
    /// provider (FLUX-027); callers must not hand-maintain a duplicate copy.
    #[must_use]
    pub fn prop_names(&self) -> Vec<&'static str> {
        let mut names: Vec<&'static str> = Vec::new();
        if let Some(p) = self.primary_prop {
            names.push(p);
        }
        if let Some(p) = self.handler_prop {
            names.push(p);
        }
        if let Some(p) = self.label_prop {
            names.push(p);
        }
        names
    }

    /// All registered primitive specs, in source order.
    ///
    /// This is the authoritative, single-source-of-truth list of every built-in
    /// primitive's surface name and prop surface (its `primary_prop` /
    /// `handler_prop` / `label_prop`). Consumers that need the set of known
    /// prop names — e.g. the LSP completion provider (FLUX-027) — must read it
    /// from here rather than maintaining a parallel list that can drift from
    /// the registry. The parity test `registry_covers_every_prelude_primitive`
    /// fails if the registry ever desyncs from what `flux_types::prelude`
    /// registers, so this list is guaranteed to match the compiler.
    #[must_use]
    pub fn all() -> &'static [PrimitiveSpec] {
        registry::all()
    }
}
