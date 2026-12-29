//! `Lowerer` construction, finish and interning for the lowering module
//! (FLUX-088 split): the [`Lowerer::new`]/[`Lowerer::finish`] lifecycle, the
//! component/string/signal/handler-id allocators, the prop-index registry
//! wrapper (audit P2.9) and the ADR-0027 Phase 2/3 signal-graph metadata
//! emission (T13 `signal_deps`, T14 `prop_thunk`/`prop_layout`).

use flux_parser::Expr;
use flux_syntax::{ComponentId, NodeId, Span, Value};
use flux_types::TypedAST;

use super::LoweringError;
use super::mono;
use super::props::{narrow_bytecode_len, prop_index_for_name};
use crate::builder::ArenaBuilder;
use crate::closure::ClosureIR;
use crate::instance::InstanceRegistry;
use crate::lower::bytecode::{IrMetadata, collect_read_signals, compile_prop_thunk};
use crate::lower::{LoweredIr, Lowerer};

impl<'a> Lowerer<'a> {
    pub(super) fn new(typed: &'a TypedAST) -> Self {
        Self {
            typed,
            builder: ArenaBuilder::new(),
            name_to_component: std::collections::HashMap::new(),
            next_component: ComponentId::from(0u32),
            closures: std::collections::HashMap::new(),
            prop_thunks: std::collections::HashMap::new(),
            signal_scope: Vec::new(),
            state_seed: Vec::new(),
            signal_decls: Vec::new(),
            signal_counter: flux_syntax::SignalId::from(0u32),
            handler_counter: flux_syntax::HandlerId::from(0u32),
            mono: mono::MonoTable::new(typed),
            record_ctors: std::collections::HashSet::new(),
            component_decls: std::collections::HashMap::new(),
            prop_indices: std::collections::HashMap::new(),
            inline_salt: None,
        }
    }

    /// Interns a prop name → `PropIdx`, erroring on `FNV-1a` slot collisions
    /// (audit P2.9). The free function `prop_index_for_name` stays public
    /// for tests; this method wraps it with a collision-detecting registry.
    pub(super) fn intern_prop_index(
        &mut self,
        name: &str,
    ) -> Result<flux_syntax::PropIdx, LoweringError> {
        let idx = prop_index_for_name(name);
        let key = idx;
        if let Some(existing) = self.prop_indices.get(&key) {
            if existing != name {
                return Err(LoweringError::new(
                    format!(
                        "prop name collision on FNV slot {idx:?}: '{existing}' vs '{name}' — \
                         extend PropIdx or rename (audit P2.9)"
                    ),
                    Span::new(0, 0, 0),
                ));
            }
        } else {
            self.prop_indices.insert(key, name.to_owned());
        }
        Ok(idx)
    }

    pub(super) fn finish(self) -> LoweredIr {
        let arena = self.builder.finish();
        // Sort by `ComponentId` so the emitted order is deterministic.
        //
        // `name_to_component` is an `AHashMap<String, ComponentId>` with a
        // per-process random seed, so a raw `.iter()` produces a different
        // order on every run for the same logical content. That flipped the
        // bytes of downstream fixtures (e.g. the `Column`/`Button` section in
        // `counter_init_frame.bin`) between two runs of the fixture generator,
        // making the golden bytes nondeterministic.
        //
        // The wire contract only requires uniqueness of `(ComponentId, name)`;
        // sorting by the id gives a canonical order without touching the
        // hot-path map. This mirrors the sorted-by-key discipline already
        // applied to `signal_deps_map` values and the fixture encoder's
        // `source_map` (FileId-ascending).
        let mut component_names: Vec<(flux_syntax::ComponentId, String)> = self
            .name_to_component
            .iter()
            .map(|(name, id)| (*id, name.clone()))
            .collect();
        component_names.sort_by_key(|(id, _)| *id);
        LoweredIr {
            arena,
            closures: self.closures,
            prop_thunks: self.prop_thunks,
            state_seed: self.state_seed,
            signal_decls: self.signal_decls,
            component_names,
            monomorphizations: self.mono.into_resolved(),
            instances: InstanceRegistry::new(),
        }
    }

    /// Interns a component/primitive name, returning a stable [`ComponentId`].
    pub(super) fn intern_component(&mut self, name: &str) -> ComponentId {
        if let Some(&id) = self.name_to_component.get(name) {
            return id;
        }
        self.next_component = ComponentId::from(self.next_component + 1);
        let id = self.next_component;
        self.name_to_component.insert(name.to_owned(), id);
        id
    }

    /// Interns a string value, returning its [`Value::Str`] handle.
    ///
    /// Interning flows through the [`ArenaBuilder`] so the accumulated table is
    /// carried into the finished arena (Gap G3 — every `Value::Str(id)` stays
    /// resolvable from `arena.string_table()`).
    pub(super) fn intern_str(&mut self, text: &str) -> Value {
        let id = self.builder.intern_string(text);
        Value::Str(id)
    }

    /// Allocates a fresh [`SignalId`](flux_syntax::SignalId) for a state cell in the current component.
    pub(super) fn next_signal(&mut self) -> flux_syntax::SignalId {
        self.signal_counter = flux_syntax::SignalId::from(self.signal_counter + 1);
        self.signal_counter
    }

    /// Allocates a fresh [`HandlerId`](flux_syntax::HandlerId) for a compiled handler.
    pub(super) fn next_handler(&mut self) -> flux_syntax::HandlerId {
        self.handler_counter = flux_syntax::HandlerId::from(self.handler_counter + 1);
        self.handler_counter
    }

    /// Emits the ADR-0027 Phase 2/3 signal-graph metadata for `node_id`
    /// (T13 `signal_deps`, T14 `prop_thunk`/`prop_layout`).
    ///
    /// `prop_exprs` are the node's prop value expressions (primitives only);
    /// `control_exprs` are the node's control expressions (cond / collection /
    /// key / scrutinee). The signal-set is the single source of truth derived
    /// from this same walk (never computed twice): when the prop expressions
    /// compile into a thunk, its captured `READ_SIGNAL` set *is* `signal_deps`;
    /// otherwise a plain recursive walk yields the same set as a fallback.
    pub(super) fn emit_signal_metadata(
        &mut self,
        node_id: NodeId,
        prop_exprs: &[(flux_syntax::PropIdx, &Expr)],
        control_exprs: &[&Expr],
    ) -> Result<(), LoweringError> {
        let scope = &self.signal_scope;
        if !prop_exprs.is_empty() {
            let mut intern = |s: &str| self.builder.intern_string(s);
            match compile_prop_thunk(
                prop_exprs,
                &IrMetadata {
                    field_indices: &self.typed.field_indices,
                    expr_types: &self.typed.types,
                },
                scope,
                &mut intern,
            ) {
                Ok((bytecode, deps, layout)) => {
                    let thunk_id = self.next_handler();
                    let closure =
                        ClosureIR::new(thunk_id, bytecode, deps.clone(), Span::new(0, 0, 0));
                    self.prop_thunks.insert(node_id, closure);
                    let closure_ref = flux_syntax::ClosureRef {
                        hash: crate::lower::bytecode::hash_closure_placeholder(
                            &self.prop_thunks[&node_id].bytecode,
                            &deps,
                        ),
                        bytecode_offset: 0,
                        bytecode_len: narrow_bytecode_len(
                            self.prop_thunks[&node_id].bytecode.len(),
                        )?,
                        captured_signals: deps.clone(),
                        span: Span::new(0, 0, 0),
                        excerpt: None,
                    };
                    self.builder
                        .signal_metadata(node_id, deps, Some(closure_ref), layout, None);
                    return Ok(());
                }
                Err(_) => {
                    // Prop form cannot be compiled to the MLP envelope (e.g. a
                    // capability call); fall through to the control-only path so
                    // `signal_deps` still records every read, just without a thunk.
                }
            }
        }
        // Control-only nodes (If/When/ForEach/Match) or thunk-compile failure:
        // collect reads from control + prop exprs and emit no thunk.
        let mut all: Vec<&Expr> = control_exprs.to_vec();
        for (_, expr) in prop_exprs {
            all.push(*expr);
        }
        let deps = collect_read_signals(&all, scope);
        self.builder
            .signal_metadata(node_id, deps, None, Vec::new(), None);
        Ok(())
    }
}
