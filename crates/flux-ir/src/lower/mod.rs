//! AST → `TypedAST` → reactive-tree IR lowering (FLUX-018).
//!
//! This module walks a [`flux_parser::Ast`] that has already been type-checked
//! into a [`flux_types::TypedAST`] and emits the packed [`IRArena`] that the
//! differ and wire codec consume. Every emitted node carries the *same*
//! [`flux_syntax::NodeId`] that the type checker used to key `typed.types`, so downstream
//! code can look up the inferred type for an IR node by ID (ADR-0027 — the
//! "node-ID bridge"). The shared identifier type is [`flux_syntax::NodeId`].
//!
//! # The ADR-0027 bridge
//!
//! The type checker records every expression under
//! `compute_node_id(0, 10, span, None)` and every declaration under
//! `compute_node_id(0, decl_tag, span, None)` — always with parent `0` (see
//! `flux-types/src/checker.rs`). Lowering must reproduce that exact
//! `(parent, tag, span, key)` tuple for each node it emits, which is why this
//! crate delegates to the canonical `flux_syntax::compute_node_id` and never
//! re-derives IDs with a local hash. The node's [`NodeKind`] (`Component`,
//! `Primitive`, …) is a *separate* wire discriminant from the structural tag
//! used for the ID.
//!
//! # Handlers
//!
//! Handler bodies are compiled to [`ClosureIR`] bytecode (Appendix E) and
//! registered in the arena's closure table. The wire transport for that
//! bytecode is a follow-up (Gap G1, `flux-ir-serde` second pass); this module
//! ships the `ClosureIR` only — see `handler.rs`.
//!
//! Module map (FLUX-088 split; behaviour byte-identical to the pre-split
//! monolith, mirroring the slice-2 `bytecode.rs` split):
//! - [`intern`] — `Lowerer` construction/finish, component/string/handler-id
//!   interning, ADR-0027 signal-graph metadata emission.
//! - [`component`] — declaration + component + block lowering.
//! - [`expr`] — UI-expression lowering (`If`/`ForEach`/`When`/`Match`).
//! - [`call`] — call-site lowering, prop collection and component inlining.
//! - [`value`] — argument-value lowering (literals, lambdas, records, strings).
//! - [`props`] — the stable FNV-1a prop-index table helpers.
//! - [`tests`] — unit tests for the prop-index and narrowing helpers.

pub(crate) mod bytecode;
pub(crate) mod call;
pub(crate) mod component;
pub(crate) mod error;
pub(crate) mod expr;
pub(crate) mod ids;
pub(crate) mod intern;
pub(crate) mod mono;
pub(crate) mod props;
pub(crate) mod value;

#[cfg(test)]
mod tests;

pub use bytecode::{HandlerCompileError, HandlerCtx, compile_handler, compile_handler_with_params};
pub use error::LoweringError;
pub use mono::{Monomorphization, mangle_specialised};
pub use props::{detect_prop_index_collision, prop_index_for_name};

use flux_parser::{Ast, ComponentDecl};
use flux_syntax::{ComponentId, NodeId};
use flux_types::TypedAST;

use crate::arena::IRArena;
use crate::builder::ArenaBuilder;
use crate::closure::ClosureIR;
use crate::instance::InstanceRegistry;

/// Whether `kind` is a UI-producing expression that should become its own
/// child node in the reactive tree.
///
/// `let`, `onMount`/`onCleanup`/`effect`, `provide`, `useContext`, `resource`
/// and `createRef` are not UI producers — they are handled by the codegen layer
/// from the AST and contribute no child node. Skipping them here lets component
/// bodies that bind refs or declare lifecycle hooks still lower.
fn is_ui_expr(kind: &flux_parser::ExprKind) -> bool {
    matches!(
        kind,
        flux_parser::ExprKind::Call { .. }
            | flux_parser::ExprKind::If { .. }
            | flux_parser::ExprKind::When { .. }
            | flux_parser::ExprKind::ForEach { .. }
            | flux_parser::ExprKind::Match { .. }
    )
}

/// The fully lowered program.
///
/// Returned by [`lower`]; bundles the packed [`IRArena`], the handler closure
/// table (keyed by [`flux_syntax::HandlerId`]), the per-node prop thunks
/// (ADR-0027 T14, keyed by [`flux_syntax::NodeId`]), and the per-component
/// [`InstanceRegistry`] that lets the host app preserve state across hot swaps.
#[derive(Clone, Debug)]
pub struct LoweredIr {
    /// The packed reactive tree.
    pub arena: IRArena,
    /// Handler closures, keyed by their [`flux_syntax::HandlerId`].
    pub closures: std::collections::HashMap<flux_syntax::HandlerId, ClosureIR>,
    /// Prop thunks, keyed by the [`flux_syntax::NodeId`] of the node they
    /// materialise. Each thunk's bytecode is the body of one `ClosureIR`
    /// (reusing the handler-closure machinery) and is referenced from the
    /// node's `prop_thunk` closure reference on the wire.
    pub prop_thunks: std::collections::HashMap<flux_syntax::NodeId, ClosureIR>,
    /// Initial values for state signals, keyed by their allocated id.
    pub state_seed: Vec<(flux_syntax::SignalId, flux_syntax::Value)>,
    /// Named signal declarations, paired with their allocated id — one entry
    /// per `state`/`derived` declaration, in lowering order (FLUX-034). This
    /// is the single authority for resolving a user-written signal name
    /// (`$count`) to the [`flux_syntax::SignalId`] the handler bytecode
    /// writes: headless tests, DevTools, and diagnostics all resolve names
    /// through it instead of re-deriving allocation order.
    pub signal_decls: Vec<(String, flux_syntax::SignalId)>,
    /// Component-name interning: `(ComponentId, name)` pairs so the dev server
    /// can ship them in the Init frame's string table (Appendix D §D.9), letting
    /// a host resolve each node's adapter from its `ComponentId`.
    pub component_names: Vec<(flux_syntax::ComponentId, String)>,
    /// Generic instantiations this program specialised, in resolution order
    /// (roadmap Phase 1). Each entry names one monomorphised component the
    /// release backends must emit as its own native type. Empty when the
    /// program uses no generic components.
    pub monomorphizations: Vec<Monomorphization>,
    /// Live component-instance registry.
    pub instances: InstanceRegistry,
}

impl LoweredIr {
    /// Returns the closure registered for `handler`, if any.
    #[must_use]
    pub fn closure(&self, handler: flux_syntax::HandlerId) -> Option<&ClosureIR> {
        self.closures.get(&handler)
    }

    /// Returns `true` when the program contains at least one generic
    /// instantiation the backends must monomorphise.
    #[must_use]
    pub fn requires_monomorph(&self) -> bool {
        !self.monomorphizations.is_empty()
    }

    /// Returns the specialised (mangled) names of every instantiation, in
    /// resolution order.
    #[must_use]
    pub fn specialised_names(&self) -> Vec<&str> {
        self.monomorphizations
            .iter()
            .map(|m| m.mangled.as_str())
            .collect()
    }
}

/// Lowers a type-checked program into the reactive-tree IR.
///
/// `lower` walks `ast` in declaration order and packs a [`Node`](crate::builder::Node) per
/// runtime-relevant surface construct. The returned [`LoweredIr::arena`] carries
/// exactly the [`flux_syntax::NodeId`]s the type checker assigned (see the bridge note on
/// this module), so `typed.types.keys()` and `arena.all_ids()` are the same set
/// for every node the type checker typed.
///
/// # Errors
///
/// Returns [`LoweringError`] (carrying a [`flux_syntax::Span`]) when lowering cannot proceed
/// on well-typed input — for example a component the type checker typed but
/// lowering cannot resolve, or a handler whose body uses an unsupported form.
/// Malformed-*but-typed* input never panics.
///
/// # Examples
///
/// ```rust
/// use flux_ir::lower;
/// use flux_parser::parse;
/// use flux_types::type_check;
///
/// let src = "compo Hello\n  state count: Int = 0\n  Button(text: \"tap\")\n";
/// let ast = parse(src, 0, "hello.flux").unwrap();
/// let typed = type_check(&ast).expect("well-typed");
/// let lowered = lower(&ast, &typed).expect("lowers");
/// assert_eq!(lowered.arena.len(), 2);
/// ```
pub fn lower(ast: &Ast, typed: &TypedAST) -> Result<LoweredIr, LoweringError> {
    lower_with_handler_base(ast, typed, 0)
}

/// Like [`lower`], but seeds the handler-id allocator at `handler_base`.
///
/// Audit fix (theme #2): each call to [`lower`] previously restarted handler
/// ids at 0. Multi-file projects (which `flux build` and the dev server both
/// compile file-by-file and merge) produced *the same* ids in every file —
/// handler 1 of `main.flux` and handler 1 of `counter.flux` collided in the
/// merged closure stream, which `write_closures` correctly rejects as a
/// duplicate-id panic. The caller now advances `handler_base` by the count of
/// handlers each file emitted so ids remain globally unique across the merge.
pub fn lower_with_handler_base(
    ast: &Ast,
    typed: &TypedAST,
    handler_base: u32,
) -> Result<LoweredIr, LoweringError> {
    let mut lowerer = Lowerer::new(typed);
    lowerer.handler_counter = flux_syntax::HandlerId::from(handler_base);
    for decl in &ast.decls {
        lowerer.lower_decl(decl)?;
    }
    Ok(lowerer.finish())
}

/// State threaded through a single [`lower`] run.
struct Lowerer<'a> {
    typed: &'a TypedAST,
    builder: ArenaBuilder,
    /// Interned component/primitive names → dense [`ComponentId`].
    name_to_component: std::collections::HashMap<String, ComponentId>,
    /// Next [`ComponentId`] to assign.
    next_component: ComponentId,
    /// All compiled closures, keyed by [`HandlerId`].
    closures: std::collections::HashMap<flux_syntax::HandlerId, ClosureIR>,
    /// Compiled prop thunks (ADR-0027 T14), keyed by the node id they
    /// materialise.
    prop_thunks: std::collections::HashMap<flux_syntax::NodeId, ClosureIR>,
    /// Signals owned by the enclosing component, named for handler capture.
    signal_scope: Vec<(String, flux_syntax::SignalId)>,
    /// Initial values for state signals, paired with their allocated id.
    state_seed: Vec<(flux_syntax::SignalId, flux_syntax::Value)>,
    /// Named state/derived declarations, paired with their allocated id
    /// (exposed on [`LoweredIr`] for signal-name resolution, FLUX-034).
    signal_decls: Vec<(String, flux_syntax::SignalId)>,
    /// Per-component signal allocator (resets each component).
    signal_counter: flux_syntax::SignalId,
    /// Handler allocator (monotonic across the whole program).
    handler_counter: flux_syntax::HandlerId,
    /// Generic-instantiation cursor (roadmap Phase 1).
    mono: mono::MonoTable,
    /// Names of record types declared with `record Name { … }`; calls to these
    /// construct values (FLUX-072), not capability invocations.
    record_ctors: std::collections::HashSet<String>,
    /// Declared component bodies, retained so `lower_call` can inline a
    /// component's body at the call site — binding its `prop`s to the call's
    /// argument signals. This is what lets `TaskRow(task: item, …)` inside a
    /// `ForEach` read the per-row `itemSlot` directly instead of an unseeded
    /// component-global prop signal (the "tasks not rendered" bug, FLUX-072).
    component_decls: std::collections::HashMap<String, ComponentDecl>,
    /// Audit P2.9: prop-index registry so FNV collisions are detected
    /// at compile time instead of silently overwriting SET_FIELD slots.
    prop_indices: std::collections::HashMap<u16, String>,
    /// When set, the NodeId of the call-site expression whose inlined
    /// component body we are currently lowering. Mixed into every
    /// `expr_node_id` derivation so two inlinings of the same body
    /// produce distinct child ids (audit C6 — without it the arena
    /// silently keeps only the last).
    inline_salt: Option<NodeId>,
}
