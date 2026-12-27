//! The shared structural emitter for both Flux release backends (FLUX-047).
//!
//! [`Emitter`] walks the lowered reactive tree — whose *structure* (which nodes
//! exist and how they nest) is the source of truth — and renders native source
//! node by node, recovering per-node semantics (name, props, interpolations)
//! from the AST through the node-ID [`Bridge`]. The language-specific syntax is
//! supplied by the [`Backend`] trait, so this module contains no `if swift`
//! branches and is shared verbatim by `flux-codegen-kotlin` and
//! `flux-codegen-swift`.
//!
//! Indentation is driven by two backend constants: [`Backend::INDENT_UNIT`]
//! (spaces per level) and [`Backend::CHILD_STEP`] (how far a container's
//! children sit inside the container open line). This keeps the Kotlin and
//! Swift indentation tables identical to the pre-refactor output (Kotlin 4-space
//! units with children one level in; Swift 1-space units with children four
//! spaces in).
//!
//! The per-responsibility renderers live in submodules (one responsibility per
//! module, AGENTS.md §2.1): [`component`] emits component declarations,
//! [`node`] dispatches structural nodes, [`primitive`] renders registry-driven
//! primitive calls, [`props`] renders call arguments, [`control_flow`] the
//! conditional/loop/navigation forms, and [`indent`] the whitespace prefix.

use flux_ir::LoweredIr;
use flux_parser::Expr;
use flux_syntax::NodeId;
use std::collections::HashMap;

use crate::backend::Backend;
use crate::bridge::Bridge;
use crate::expressions::render_expr;

mod component;
mod control_flow;
mod indent;
mod node;
mod primitive;
mod props;

/// State threaded through a single [`Emitter::emit_program`] run.
pub struct Emitter<'a, B: Backend> {
    /// Defensive: the backend is zero-sized, but we keep the param for clarity.
    _backend: std::marker::PhantomData<B>,
    /// The lowered reactive tree (structure).
    pub(crate) lowered: &'a LoweredIr,
    /// The node-ID bridge back to the surface AST (semantics).
    pub(crate) bridge: &'a Bridge,
    /// The accumulated native source.
    pub(crate) out: String,
    /// The `NodeId` of the component currently being emitted (so a stateless
    /// helper can recover the node's children without threading `id` everywhere).
    pub(crate) current_id: NodeId,
    /// Generic-parameter → concrete-arg substitution for the component currently
    /// being emitted (empty for a non-generic or the generic template; maps e.g.
    /// `T` → `Int` when emitting the `Counter_Int` monomorphisation). Applied by
    /// `native_type` so a specialised struct carries concrete prop/state types.
    pub(crate) subst: HashMap<String, String>,
}

impl<'a, B: Backend> std::fmt::Debug for Emitter<'a, B> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Emitter")
            .field("backend", &std::any::type_name::<B>())
            .field("out_len", &self.out.len())
            .finish()
    }
}

impl<'a, B: Backend> Emitter<'a, B> {
    /// Creates an emitter over `lowered` and its bridge.
    pub fn new(lowered: &'a LoweredIr, bridge: &'a Bridge) -> Self {
        Self {
            _backend: std::marker::PhantomData,
            lowered,
            bridge,
            out: String::new(),
            current_id: NodeId::from(0u32),
            subst: HashMap::new(),
        }
    }

    /// Consumes the emitter, returning the generated native source.
    #[must_use]
    pub fn finish(self) -> String {
        self.out
    }

    /// Emits an entire program: prelude, algebraic types, then one component per
    /// lowered `Component` node, in packing order.
    pub fn emit_program(&mut self) {
        // FLUX-047: emit the backend's prelude (imports / package decl) first,
        // so generated sources are self-contained and compile standalone.
        self.push_raw(B::prelude());
        self.emit_sum_types();
        // FLUX-043: emit the native design-token theme extension once, before
        // the components, so every component can reference tokens by name
        // (e.g. `FluxTheme.colorPrimary`) instead of per-component literals.
        self.push_raw(&B::theme_extension(crate::primitives::theme_tokens()));
        self.push_raw("\n");
        let ids: Vec<NodeId> = self.lowered.arena.all_ids().collect();
        let mut first = true;
        for id in ids {
            let Some(node) = self.lowered.arena.get(id) else {
                continue;
            };
            if node.kind() != flux_syntax::NodeKind::Component {
                continue;
            }
            // Skip component *call* nodes: their IDs are expression-tagged
            // (ExprTag) and are emitted inline by `emit_node` when the parent
            // component's body is traversed. Only emit the *declaration* nodes
            // (DeclTag IDs that the bridge recognises).
            if self.bridge.component(id).is_none() {
                continue;
            }
            if !(first && self.bridge.types().is_empty()) {
                self.out.push('\n');
            }
            first = false;
            self.emit_component(id);
        }
    }

    /// Emits every algebraic type preceding the components.
    fn emit_sum_types(&mut self) {
        let mut first = true;
        // FLUX-077: emit record (product type) declarations so they can be
        // referenced by name in state/prop types. The native product-type
        // spelling differs per language, so this delegates to
        // `Backend::emit_record_type` — the old code hardcoded the Swift
        // `struct Name { let f: T }` form here and spliced it into Kotlin
        // output, where `struct`/`let` are syntax errors.
        for rec in self.bridge.records() {
            if !first {
                self.push_raw("\n");
            }
            first = false;
            B::emit_record_type(self, rec);
        }
        for sum in self.bridge.types() {
            if !first {
                self.push_raw("\n");
            }
            first = false;
            B::emit_sum_type(self, sum);
        }
    }

    /// Writes `text` at `indent` levels, followed by a newline.
    pub fn line(&mut self, indent: usize, text: &str) {
        self.out.push_str(Self::indent_prefix(indent));
        self.out.push_str(text);
        self.out.push('\n');
    }

    /// Appends a raw string (e.g. a blank separator line) with no indentation.
    pub fn push_raw(&mut self, s: &str) {
        self.out.push_str(s);
    }

    /// Writes a complete line with no indentation (used by backend component/
    /// sum-type header hooks, which manage their own formatting).
    pub fn append_line(&mut self, text: &str) {
        self.out.push_str(text);
        self.out.push('\n');
    }

    /// Renders an expression to native text using this emitter's backend.
    #[must_use]
    pub fn render(&self, expr: &Expr) -> String {
        render_expr::<B>(expr)
    }

    /// Looks up the surface expression recorded for a lowered node id.
    #[must_use]
    pub fn lookup_expr(&self, id: NodeId) -> Option<&Expr> {
        self.bridge.expr(id)
    }

    /// Returns the flattened child node ids of `node` (resolving splices).
    pub fn child_ids(node: flux_ir::NodeView<'_>) -> Vec<NodeId> {
        let mut ids = Vec::new();
        for child in node.children() {
            for id in child.node_ids() {
                ids.push(id);
            }
        }
        ids
    }
}
