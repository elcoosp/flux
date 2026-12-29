//! The compile pipeline: source → parse → type check → lower → diff → frame.
//!
//! [`Pipeline`] owns the last-good [`LoweredIr`] for the project plus the
//! server-side [`DependencyIndex`] derived from each tree's `signal_deps`
//! (ADR-0027 Phase 2, server half). Compiling a source snapshot either advances
//! that state and yields the frame to ship, or returns a [`Diagnostic`] — in
//! which case the previous good tree is retained and no `Delta` is produced
//! (spec §D.12.3).
//!
//! # Module layout (FLUX-088 split of the former 1813-line `pipeline.rs`)
//!
//! One single-responsibility module per pipeline responsibility, with this
//! file keeping the pipeline state ([`Pipeline`]) and the vocabulary every
//! module shares — the same facade shape the `telemetry.rs` split uses
//! (FLUX-088 slice 6):
//!
//! - `compile`: the public compile loop — diff against the last-good tree,
//!   `Init`/`Delta`/`Unchanged` selection, audit-H14 error-frame fallbacks and
//!   the last-good-state advance;
//! - `lower`: parse → type check → lower per file, the FLUX-074 incremental
//!   cache and the merge into one [`TreeCompilation`];
//! - `dispatch`: the ADR-0027 signal→node dependency index and the
//!   minimal-patch dispatch delta;
//! - `frames`: `Init`/`Delta`/`Error` wire-frame assembly (spec §D.12.2/§D.1/
//!   §D.12.3);
//! - `queries`: read-only queries over the last-good tree — codegen inputs,
//!   `CALL_CAP` requirements, the DevTools source map, perf records;
//! - `sources`: source-snapshot bookkeeping (monotonic file ids, set/remove);
//! - `host_strings` / `tree`: the previously extracted helpers.

/// The result of compiling all source snapshots at once: the merged wire arena,
/// the handler closure table, and the per-file `(path, LoweredIr, Ast)` bundles
/// used by the release codegen path.
#[derive(Debug)]
struct TreeCompilation {
    /// Merged arena for the wire frame.
    arena: IRArena,
    /// Handler closures across all files.
    ///
    /// This includes each node's compiled prop thunk (ADR-0027 T14 / ADR-0043):
    /// a thunk is a closure like any other, and shipping it in the frame's
    /// shared handler blob is what lets the host resolve a node's `prop_thunk`
    /// `ClosureRef` to real bytecode and evaluate it on dirty reconciliation.
    closures: Vec<flux_ir::ClosureIR>,
    /// Initial state-signal values, gathered from every source's lowered IR.
    state_seed: Vec<(flux_syntax::SignalId, flux_syntax::Value)>,
    /// Named state/derived declarations, gathered from every source's lowered
    /// IR (FLUX-034 signal-name resolution).
    signal_decls: Vec<(String, flux_syntax::SignalId)>,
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
}

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use flux_ir::{IRArena, LoweredIr};
use flux_parser::Ast;
use flux_syntax::{FileId, StringId};

use crate::dispatch::{DependencyIndex, NodeSignalDeps};

use host_strings::HostStrings;

mod compile;
mod dispatch;
mod frames;
pub(crate) mod host_strings;
mod lower;
mod queries;
mod sources;
pub(crate) mod tree;

#[cfg(test)]
mod compile_tests;
#[cfg(test)]
mod frames_tests;
#[cfg(test)]
mod lower_tests;
#[cfg(test)]
mod queries_tests;
#[cfg(test)]
mod sources_tests;

/// One per-file entry of the FLUX-074 item-B incremental-lower cache.
///
/// Round-21 fix: the entry must record the `handler_base` the IR was lowered
/// against. The cached `LoweredIr`'s handler ids were allocated starting at
/// that base; a cache hit under a *different* current base would splice ids
/// that collide with the freshly lowered files' ids, and `write_closures`
/// (flux-ir-serde) panics on the duplicate handler id in the merged closure
/// stream. A hit is therefore only valid when the base has not moved.
#[derive(Debug)]
struct CachedLower {
    /// The exact source text the IR was lowered from.
    source: String,
    /// The handler-id seed (`compile_one`'s `handler_base`) used at lower time.
    handler_base: u32,
    /// The lowered program.
    lowered: LoweredIr,
    /// The parsed AST retained for the release codegen path.
    ast: Ast,
}

/// The outcome of compiling one source snapshot.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub enum Compiled {
    /// The first successful compile: ship a full `Init`.
    Init(Vec<u8>),
    /// A successful recompile that changed the tree: ship a `Delta`.
    Delta(Vec<u8>),
    /// A successful recompile that changed nothing: ship nothing.
    Unchanged,
}

/// Per-phase timings recorded when `--profile` is enabled.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PhaseTimings {
    /// Time spent in [`flux_parser::parse`].
    pub parse: std::time::Duration,
    /// Time spent in [`flux_types::type_check`].
    pub type_check: std::time::Duration,
    /// Time spent in [`flux_ir::lower()`].
    pub lower: std::time::Duration,
    /// Time spent in [`flux_differ::diff`].
    pub diff: std::time::Duration,
    /// Time spent serializing the frame.
    pub serialize: std::time::Duration,
}

/// The incremental compile pipeline for one project root.
///
/// The pipeline is single-threaded state; the server guards it with a mutex and
/// drives it from the file-watch task.
#[derive(Debug)]
pub struct Pipeline {
    root: PathBuf,
    /// Source snapshot per watched file, keyed by its assigned [`FileId`].
    sources: BTreeMap<FileId, (PathBuf, String)>,
    /// Stable `path → FileId` assignment (insertion-ordered; ids are never
    /// reused once removed — see [`next_file_id`](Self::next_file_id)).
    file_ids: BTreeMap<PathBuf, FileId>,
    /// Monotonic [`FileId`] allocator (round-21 fix). `file_ids.len()` reused
    /// ids after [`remove_file`](Self::remove_file) shrank the map, so a new
    /// file could silently take over a live file's id and overwrite its source
    /// snapshot. The counter only ever moves forward.
    next_file_id: u32,
    /// The last successfully lowered program, or `None` before the first
    /// successful compile.
    last_good: Option<LoweredIr>,
    /// Per-source lowered programs from the last good compile, for the release
    /// codegen path. Empty before the first successful compile.
    last_sources: Vec<(PathBuf, LoweredIr, Ast)>,
    /// Monotonic wire sequence number.
    seq: u32,
    profile: bool,
    /// Timings of the most recent compile.
    timings: PhaseTimings,
    /// Reverse `SignalId → {NodeId}` index used to scope dispatch patches to the
    /// nodes that actually read a written signal (ADR-0027 Phase 2). Inactive
    /// until the lowered tree carries `signal_deps` (injected via
    /// [`set_signal_deps`](Self::set_signal_deps) until FA-IRWIRE lands T13).
    index: DependencyIndex,
    /// Per-node `signal_deps` for the last good tree. `None` before the first
    /// compile or when no dependency data is available, which leaves `index`
    /// inactive and degrades the server to coarse frames.
    signal_deps: Option<Vec<NodeSignalDeps>>,
    /// Strings interned on behalf of a connected host (brittleness 4a).
    ///
    /// Kept separate from the compiler's arena table so a host request can never
    /// perturb the ids the tree itself was serialised with. Ids reported to the
    /// host are dense within the module's own reserved region.
    host_strings: HostStrings,
    /// Reusable scratch buffer for frame encoding (OPT-B). Held across compiles
    /// so the per-edit `Delta`/`Init` hot path performs no fresh allocation
    /// after warm-up — the encoder clears and refills it in place.
    scratch: Vec<u8>,
    /// Per-file lowered result cache keyed by [`FileId`], storing the source
    /// snapshot it was produced from so an unchanged file is **not** re-parsed,
    /// re-type-checked, or re-lowered on a recompile (FLUX-074, item B:
    /// incremental lowering — bounded work to the changed subtree).
    file_cache: BTreeMap<FileId, CachedLower>,
    /// Number of files actually (re-)lowered in the most recent
    /// compile — incremented only when a file's source differs from its cache
    /// entry. Used as the bounded-work metric for FLUX-074 item B.
    lower_count: u64,
}

impl Pipeline {
    /// Creates an empty pipeline rooted at `root`.
    #[must_use]
    pub fn new(root: impl AsRef<Path>, profile: bool) -> Self {
        Self {
            root: root.as_ref().to_path_buf(),
            sources: BTreeMap::new(),
            file_ids: BTreeMap::new(),
            next_file_id: 0,
            last_good: None,
            last_sources: Vec::new(),
            seq: 0,
            profile,
            timings: PhaseTimings::default(),
            index: DependencyIndex::default(),
            signal_deps: None,
            host_strings: HostStrings::default(),
            scratch: Vec::new(),
            file_cache: BTreeMap::new(),
            lower_count: 0,
        }
    }

    /// Per-phase timings of the most recent compile.
    #[must_use]
    pub fn timings(&self) -> PhaseTimings {
        self.timings
    }

    /// Interns `text` on behalf of a host and returns its canonical
    /// [`StringId`] (brittleness 4a).
    ///
    /// A string already present in the compiled tree's own table resolves to
    /// that arena id, so the host and the wire tree agree. Anything else is
    /// interned into the server's own reserved host-string region. The returned
    /// id is always below
    /// [`flux_ir_serde::STRING_ID_CANONICAL_CEILING`], which is what lets a host
    /// drop its synthetic-hash fallback; interning the same text twice returns
    /// the same id.
    ///
    /// # Examples
    ///
    /// ```
    /// use flux_devserver::Pipeline;
    ///
    /// let mut pipeline = Pipeline::new(".", false);
    /// let first = pipeline.intern_string("tap");
    /// assert_eq!(pipeline.intern_string("tap"), first);
    /// assert!(first < flux_ir_serde::STRING_ID_CANONICAL_CEILING);
    /// ```
    pub fn intern_string(&mut self, text: &str) -> StringId {
        if let Some(last) = &self.last_good
            && let Some(id) = last.arena.string_table().lookup(text)
        {
            return id;
        }
        self.host_strings.intern(text)
    }

    /// Resolves a host-interned string previously assigned by
    /// [`intern_string`](Self::intern_string), or `None` when `id` was never
    /// handed out from the host-string region.
    #[must_use]
    pub fn resolve_host_string(&self, id: StringId) -> Option<&str> {
        self.host_strings.resolve(id)
    }

    /// Whether a good tree has been compiled at least once.
    #[must_use]
    pub fn has_tree(&self) -> bool {
        self.last_good.is_some()
    }

    /// The number of files actually (re-)lowered in the most recent
    /// [`compile`](Self::compile) — incremented only when a file's source
    /// differs from its cached entry (FLUX-074, item B: incremental lowering).
    /// Files whose source is unchanged across a recompile are reused from the
    /// cache and do not count.
    #[must_use]
    pub fn lower_count(&self) -> u64 {
        self.lower_count
    }
}
