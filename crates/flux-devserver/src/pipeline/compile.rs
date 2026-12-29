//! The public compile loop: diff the freshly merged tree against the
//! last-good one and pick the frame to ship.
//!
//! Split out of the former 1813-line `pipeline.rs` (FLUX-088): this module is
//! the orchestration half — `Init`/`Delta`/`Unchanged` selection, the audit-H14
//! error-frame fallbacks, the phase-timing log and the last-good-state advance —
//! while the parse → lower → merge half lives in [`super::lower`].

use std::time::Instant;

use flux_ir::{IRArena, LoweredIr};
use flux_syntax::{ComponentId, SignalId, Value};

use super::{Compiled, Pipeline, TreeCompilation};
use crate::error::Diagnostic;

impl Pipeline {
    /// Compiles the current source snapshots.
    ///
    /// On success the internal last-good tree advances and the frame to ship is
    /// returned. On failure the previous tree is retained and the caller ships
    /// an `Error` frame built from the returned [`Diagnostic`].
    ///
    /// # Errors
    ///
    /// Returns a [`Diagnostic`] when parsing, type checking or lowering fails.
    pub fn compile(&mut self) -> Result<Compiled, Diagnostic> {
        let compilation = self.compile_tree()?;
        let started = Instant::now();
        let outcome = self.frame_for_compilation(&compilation, started);
        self.advance_good_tree(compilation);
        // The dependency index is a pure function of the tree's `signal_deps`. The
        // real source will be the lowered nodes (FA-IRWIRE T13); until then the
        // injected set (see `set_signal_deps`) describes this same tree, so
        // re-derive the index whenever the tree advances.
        self.rebuild_index();
        if self.profile {
            self.log_phase_timings();
        }
        outcome
    }

    /// Selects the frame this compile ships: `Init` before the first good
    /// tree, `Unchanged` when the differ finds no patch, `Delta` otherwise.
    /// Serialize timing is recorded only on the paths that actually encode a
    /// frame (the `Unchanged` path encodes nothing).
    fn frame_for_compilation(
        &mut self,
        compilation: &TreeCompilation,
        started: Instant,
    ) -> Result<Compiled, Diagnostic> {
        match self.last_good.as_ref() {
            None => {
                let bytes = self.init_frame_or_error(
                    &compilation.arena,
                    &compilation.closures,
                    &compilation.state_seed,
                    &compilation.component_names,
                );
                self.timings.serialize = started.elapsed();
                Ok(Compiled::Init(bytes))
            }
            Some(previous) => {
                let diff_started = Instant::now();
                let patches = flux_differ::diff(&previous.arena, &compilation.arena);
                self.timings.diff = diff_started.elapsed();
                if patches.is_empty() {
                    Ok(Compiled::Unchanged)
                } else {
                    let bytes = self.delta_frame_or_error(
                        &compilation.arena,
                        &patches,
                        &compilation.closures,
                    );
                    self.timings.serialize = started.elapsed();
                    Ok(Compiled::Delta(bytes))
                }
            }
        }
    }

    /// Builds the first `Init` frame for `arena`, falling back to an `Error`
    /// frame on encoder overflow.
    ///
    /// Audit H14: on encoder overflow, ship an `Error` frame under the `Init`
    /// variant. Hosts dispatch by the wire frame-kind byte, so they read a
    /// valid Error frame either way.
    fn init_frame_or_error(
        &mut self,
        arena: &IRArena,
        closures: &[flux_ir::ClosureIR],
        state_seed: &[(SignalId, Value)],
        component_names: &[(ComponentId, String)],
    ) -> Vec<u8> {
        match self.try_build_init(arena, closures, state_seed, component_names) {
            Ok(b) => b,
            Err(e) => {
                let diag =
                    Diagnostic::new(format!("Init frame exceeds wire length limits: {e}"), None);
                self.error_frame(&diag)
            }
        }
    }

    /// Builds the `Delta` frame for `patches`, falling back to an `Error`
    /// frame on encoder overflow (audit H14, same rationale as the `Init`
    /// fallback).
    fn delta_frame_or_error(
        &mut self,
        arena: &IRArena,
        patches: &[flux_syntax::Patch],
        closures: &[flux_ir::ClosureIR],
    ) -> Vec<u8> {
        match self.try_build_delta(arena, patches, closures) {
            Ok(b) => b,
            Err(e) => {
                let diag =
                    Diagnostic::new(format!("Delta frame exceeds wire length limits: {e}"), None);
                self.error_frame(&diag)
            }
        }
    }

    /// Advances the last-good state: the wire tree (with the closure table
    /// folded into the arena) and the per-source codegen inputs.
    fn advance_good_tree(&mut self, compilation: TreeCompilation) {
        let TreeCompilation {
            arena,
            closures,
            state_seed,
            signal_decls,
            sources,
            prop_thunks,
            component_names,
            monomorphizations,
        } = compilation;
        self.last_good = Some(LoweredIr {
            arena,
            closures: closures.iter().map(|c| (c.id, c.clone())).collect(),
            prop_thunks: prop_thunks.clone(),
            component_names: component_names.clone(),
            monomorphizations: monomorphizations.clone(),
            state_seed: state_seed.clone(),
            signal_decls: signal_decls.clone(),
            instances: flux_ir::InstanceRegistry::new(),
        });
        self.last_sources = sources;
    }

    /// Emits the per-phase `tracing` breakdown when `--profile` is on.
    fn log_phase_timings(&self) {
        let t = self.timings;
        tracing::info!(
            parse_us = t.parse.as_micros(),
            type_check_us = t.type_check.as_micros(),
            lower_us = t.lower.as_micros(),
            diff_us = t.diff.as_micros(),
            serialize_us = t.serialize.as_micros(),
            "pipeline phase timings"
        );
    }
}
