//! The parse → type check → lower half of the pipeline: per-file lowering
//! with the FLUX-074 incremental cache, and the merge into one
//! [`TreeCompilation`] for the wire path.
//!
//! Split out of the former 1813-line `pipeline.rs` (FLUX-088): this module owns
//! the per-file lower loop and the arena merge; the orchestration that consumes
//! the result lives in [`super::compile`].

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use flux_ir::{IRArena, LoweredIr, lower_with_handler_base};
use flux_parser::Ast;
use flux_syntax::{FileId, SignalId, Value};
use flux_types::{CompileError, FluxError, ModuleLoader};

use super::tree::{display_path, merge_arenas};
use super::{CachedLower, Pipeline, TreeCompilation};
use crate::error::Diagnostic;

/// The per-file lowerings accumulated into one merged [`TreeCompilation`].
///
/// Split out of the former monolithic `compile_tree` (FLUX-088): the merge is
/// single-responsibility — absorb each file's program, and at the end build
/// the wire arena and re-key it to content-addressed ids (FLUX-074, item A).
#[derive(Default)]
struct TreeMerge {
    /// Merged arena for the wire frame; `None` until the first file lands.
    merged: Option<IRArena>,
    /// Handler closures across all files.
    ///
    /// This includes each node's compiled prop thunk (ADR-0027 T14 / ADR-0043):
    /// a thunk is a closure like any other, and shipping it in the frame's
    /// shared handler blob is what lets the host resolve a node's `prop_thunk`
    /// `ClosureRef` to real bytecode and evaluate it on dirty reconciliation.
    closures: Vec<flux_ir::ClosureIR>,
    /// Initial state-signal values, gathered from every source's lowered IR.
    state_seed: Vec<(SignalId, Value)>,
    /// Per-source lowered programs for the codegen path.
    sources: Vec<(PathBuf, LoweredIr, Ast)>,
    /// Per-node prop thunks, merged across files, retained so the last-good
    /// tree can be re-serialised into an `Init` frame for a reconnecting host.
    prop_thunks: std::collections::HashMap<flux_syntax::NodeId, flux_ir::ClosureIR>,
    /// Component-id → name pairs, merged across files, shipped in the `Init`
    /// frame so a host resolves each node's adapter from its `ComponentId`.
    component_names: Vec<(flux_syntax::ComponentId, String)>,
    /// Generic instantiations merged across files (roadmap Phase 1), so the
    /// release backends emit one specialised native type per instantiation.
    monomorphizations: Vec<flux_ir::Monomorphization>,
    /// Named state/derived declarations merged across files (FLUX-034), so the
    /// merged tree resolves user-written signal names like the per-file trees.
    signal_decls: Vec<(String, flux_syntax::SignalId)>,
    /// Running handler-id seed. Advances past every handler id a file
    /// produced so the next file's ids are globally unique within the
    /// merged closure stream (audit theme #2 — cross-file collisions used
    /// to trip `write_closures`'s duplicate-id check).
    handler_base: u32,
}

impl TreeMerge {
    /// Advances the seed past every handler id this file produced —
    /// both the top-level handlers (`lowered.closures`) and the
    /// per-node prop thunks (`lowered.prop_thunks`) share the same
    /// `HandlerId` space, and the merged closure stream needs unique
    /// ids across all of them.
    fn advance_handler_base(&mut self, lowered: &LoweredIr) {
        for id in lowered
            .closures
            .values()
            .map(|c| c.id)
            .chain(lowered.prop_thunks.values().map(|c| c.id))
        {
            self.handler_base = self.handler_base.max(id.saturating_add(1));
        }
    }

    /// Absorbs one file's lowered program into the accumulators and packs its
    /// arena into the merged wire tree.
    fn absorb(&mut self, lowered: &LoweredIr, path: &Path, ast: Ast) {
        self.closures.extend(lowered.closures.values().cloned());
        self.closures.extend(lowered.prop_thunks.values().cloned());
        self.prop_thunks.extend(
            lowered
                .prop_thunks
                .iter()
                .map(|(id, thunk)| (*id, thunk.clone())),
        );
        self.component_names
            .extend(lowered.component_names.iter().cloned());
        for mono in &lowered.monomorphizations {
            if !self.monomorphizations.contains(mono) {
                self.monomorphizations.push(mono.clone());
            }
        }
        self.state_seed.extend(lowered.state_seed.iter().cloned());
        self.signal_decls
            .extend(lowered.signal_decls.iter().cloned());
        self.sources
            .push((path.to_path_buf(), lowered.clone(), ast));
        self.merged = Some(match self.merged.take() {
            None => lowered.arena.clone(),
            // Multi-file projects merge by packing the later file's nodes
            // into the first arena; node IDs are content-derived so the
            // merge cannot collide across files with distinct spans.
            Some(base) => merge_arenas(base, &lowered.arena),
        });
    }

    /// Builds the final [`TreeCompilation`]: folds the closure bodies into the
    /// arena's own table (FLUX-014 regression) and re-keys the merged tree to
    /// content-addressed ids (FLUX-074, item A), remapping the prop-thunk
    /// table in lockstep.
    fn finish(self) -> TreeCompilation {
        // Populate the arena's closure table. `lowered.closures` (and the
        // prop_thunks folded in below) are the authoritative closure bodies, but
        // `IRArena::closure()` reads from the arena's own `closures` map, which
        // lowering never fills via `add_closure`. Without this, the differ's
        // `handlers_equal`/`emit_handler` look up `None` for every handler id
        // and emit no `Patch::Handler` on a handler-body edit — so a `count + 1`
        // -> `count + 2` change ships no closure update and both hosts keep
        // running the stale init-time body (FLUX-014 regression).
        let mut arena = self.merged.unwrap_or_default();
        for c in &self.closures {
            arena.add_closure(c.clone());
        }
        // Re-key the merged tree to content-addressed ids (FLUX-074, item A).
        // The wire path consumes ids as opaque u32; only *which* u32 each node
        // gets changes. `content_address` itself; the pipeline's *external*
        // `prop_thunks` table is keyed by the same node ids, so it must be
        // remapped in lockstep from the returned old→new map.
        let remap = arena.content_address();
        let prop_thunks = self
            .prop_thunks
            .into_iter()
            .map(|(id, thunk)| (remap.get(&id).copied().unwrap_or(id), thunk))
            .collect();
        TreeCompilation {
            arena,
            closures: self.closures,
            state_seed: self.state_seed,
            signal_decls: self.signal_decls,
            sources: self.sources,
            prop_thunks,
            component_names: self.component_names,
            monomorphizations: self.monomorphizations,
        }
    }
}

impl Pipeline {
    /// Runs parse → type check → lower over every source snapshot, merging the
    /// per-file arenas into a single tree for the wire path and retaining each
    /// file's `(path, LoweredIr, Ast)` for the codegen path.
    pub(super) fn compile_tree(&mut self) -> Result<TreeCompilation, Diagnostic> {
        self.lower_count = 0;
        let snapshots: Vec<(FileId, PathBuf, String)> = self
            .sources
            .iter()
            .map(|(id, (path, src))| (*id, path.clone(), src.clone()))
            .collect();
        let mut merge = TreeMerge::default();
        for (file_id, path, source) in snapshots {
            let display = display_path(&self.root, &path);
            let (lowered, ast) =
                self.lower_file_incremental(file_id, &source, &display, merge.handler_base)?;
            merge.advance_handler_base(&lowered);
            merge.absorb(&lowered, &path, ast);
        }
        Ok(merge.finish())
    }

    /// Returns the lowered program for `source`: the FLUX-074 cache entry when
    /// the file is unchanged and its handler base has not moved, a fresh
    /// [`compile_one`](Self::compile_one) otherwise. `lower_count` records only
    /// the files actually re-lowered.
    fn lower_file_incremental(
        &mut self,
        file_id: FileId,
        source: &str,
        display: &str,
        handler_base: u32,
    ) -> Result<(LoweredIr, Ast), Diagnostic> {
        // Incremental lowering (FLUX-074, item B): reuse the previously
        // lowered result when a file's source is unchanged, so a save that
        // touches one file does not re-parse / re-type-check / re-lower the
        // others. `lower_count` records only the files actually re-lowered.
        match self.file_cache.get(&file_id) {
            // Round-21 fix (FLUX-074 handler-base collision): a cached IR
            // may only be reused when it was lowered against the *current*
            // handler base. Its handler ids were allocated starting at
            // `cached.handler_base`; reusing it after the base moved (an
            // earlier file in this very compile gained or lost handlers)
            // splices colliding ids into the merged closure stream and
            // `write_closures` panics with "duplicate handler id". On a
            // valid hit the cached ids are exactly what a fresh lower with
            // this base would produce, so the seed below advances by the
            // cached entry's handler count, same as a fresh lower.
            Some(cached) if cached.source == source && cached.handler_base == handler_base => {
                Ok((cached.lowered.clone(), cached.ast.clone()))
            }
            _ => {
                self.lower_count += 1;
                let produced = self.compile_one(source, file_id, display, handler_base)?;
                self.file_cache.insert(
                    file_id,
                    CachedLower {
                        source: source.to_owned(),
                        handler_base,
                        lowered: produced.0.clone(),
                        ast: produced.1.clone(),
                    },
                );
                Ok(produced)
            }
        }
    }

    /// Builds a module loader that resolves `use theme` to a file under the
    /// package root: `<root>/theme.flux`, then `<root>/theme/main.flux`, then
    /// the vendored-package copies `flux add` materializes under
    /// `<root>/packages/` (roadmap §9: a root-level module always wins over a
    /// vendored package of the same name).
    ///
    /// The loader is `Send + Sync` so it can be shared with the sub-checkers the
    /// type checker spins up for transitive `use`s. `pub(crate)` so the
    /// pipeline's test modules can pin the resolution contract.
    pub(crate) fn module_loader(&self) -> ModuleLoader {
        let root = self.root.clone();
        Arc::new(move |name: &str| {
            // Audit fix: `Path::join` replaces the base path when its argument
            // is absolute, so a malicious `use /etc/passwd` could read outside
            // the project root. Reject any module name that is not a plain
            // ASCII identifier — the single source of truth is
            // `flux_types::is_safe_module_name`, the same predicate `flux add`
            // applies to package names, so `..`, `/`, absolute paths, Windows
            // drive prefixes and every other escape hatchet are forbidden here
            // exactly as they are at the vendoring seam.
            if !flux_types::is_safe_module_name(name) {
                tracing::warn!(name, "rejecting module use with unsafe path segment");
                return None;
            }
            let direct = root.join(format!("{name}.flux"));
            if direct.is_file() {
                return std::fs::read_to_string(&direct).ok();
            }
            let nested = root.join(name).join("main.flux");
            if nested.is_file() {
                return std::fs::read_to_string(&nested).ok();
            }
            // Vendored package (roadmap §9 Phase 7): `flux add` copies the
            // registry checkout under `<root>/packages/<name>/`, so the
            // package's entry module resolves from there.
            let vendored_nested = root.join("packages").join(name).join("main.flux");
            if vendored_nested.is_file() {
                return std::fs::read_to_string(&vendored_nested).ok();
            }
            let vendored_direct = root.join("packages").join(format!("{name}.flux"));
            if vendored_direct.is_file() {
                return std::fs::read_to_string(&vendored_direct).ok();
            }
            None
        })
    }

    /// Compiles one file through parse → type check → lower.
    ///
    /// Returns the lowered IR and the original parsed AST (the AST is needed by
    /// the release codegen path, which recovers names and semantics from it).
    fn compile_one(
        &mut self,
        source: &str,
        file_id: FileId,
        display: &str,
        handler_base: u32,
    ) -> Result<(LoweredIr, Ast), Diagnostic> {
        let started = Instant::now();
        let ast = flux_parser::parse(source, file_id, display)
            .map_err(|e| Diagnostic::from(FluxError::from(e)))?;
        self.timings.parse = started.elapsed();

        let started = Instant::now();
        let loader = self.module_loader();
        let typed = flux_types::type_check_with_loader(&ast, Some(loader))
            .map_err(|e| Diagnostic::from(FluxError::from(e)))?;
        self.timings.type_check = started.elapsed();

        let started = Instant::now();
        // Audit fix (multi-file handler ids): seed the `Lowerer`'s handler
        // counter at `handler_base` (the sum of every prior file's handler
        // count). Without this, each file restarted at 0, and the merged
        // closure stream carried duplicate ids that `write_closures` rejects.
        let lowered = lower_with_handler_base(&ast, &typed, handler_base).map_err(|e| {
            let flux_ir::LoweringError::Lower { message, span } = e;
            // `LoweringError` lives in `flux-ir`, which depends on `flux-types`, so
            // a `From` into `FluxError` would be a cycle; build the `Compile`
            // variant directly instead (AGENTS.md §3.5 / LANE-I).
            let err = FluxError::Compile(CompileError::from_lowering(message, span));
            Diagnostic::from(err)
        })?;
        self.timings.lower = started.elapsed();
        Ok((lowered, ast))
    }
}
