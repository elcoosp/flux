//! Wire-frame assembly for the pipeline: the `Init` frame for a (re)connecting
//! host, the recompile `Delta`, and the `Error`-frame fallback every
//! encoder-overflow caller routes through.
//!
//! Split out of the former 1813-line `pipeline.rs` (FLUX-088). All three frame
//! builders share the OPT-B scratch buffer (allocation-free after warm-up) and
//! the audit-H14 contract: overflow never kills the pipeline thread — the
//! caller ships a decodable `Error` frame instead.

use flux_ir::IRArena;
use flux_ir_serde::{Frame, InitFrame, NodeSignalMeta, WireError};
use flux_syntax::{Patch, SignalId, SourceExcerpt, Value};

use super::Pipeline;
use super::tree::{flatten_extra_nodes, root_node};
use crate::error::Diagnostic;

impl Pipeline {
    /// Builds the `Init` frame bytes for `arena` (spec §D.12.2).
    ///
    /// Returns [`WireError::LengthExceedsU16`] when the tree carries a value
    /// too large for the wire's `u16` length prefix (audit H14). Every caller
    /// — [`compile`](Self::compile) on first success,
    /// [`Self::init_frame`] on reconnect — falls back to an `Error` frame via
    /// [`Self::error_frame`] on overflow.
    pub(super) fn try_build_init(
        &mut self,
        arena: &IRArena,
        closures: &[flux_ir::ClosureIR],
        state_seed: &[(SignalId, Value)],
        component_names: &[(flux_syntax::ComponentId, String)],
    ) -> Result<Vec<u8>, WireError> {
        let root = root_node(arena);
        let extra_nodes = flatten_extra_nodes(&root, arena);
        tracing::debug!(
            "build_init root id={} kind={:?} component_id={} extra={}",
            root.id,
            root.kind,
            root.component_id,
            extra_nodes.len()
        );
        let source_map = self.source_map();
        let signal_meta = signal_meta_for(arena);
        let mut frame: InitFrame = Frame::init(
            &root,
            &extra_nodes,
            state_seed,
            &source_map,
            arena.string_table(),
            component_names,
            closures,
            &signal_meta,
        );
        self.seq = self.seq.wrapping_add(1);
        frame.seq = self.seq;
        // Reuse the scratch buffer (OPT-B) so the per-connection Init path is
        // allocation-free after warm-up. Fallible now (audit H14 cascade);
        // the caller decides whether to fall back to an Error frame.
        frame.try_encode_into(&mut self.scratch)?;
        Ok(self.scratch.clone())
    }

    /// Builds the `Delta` frame bytes for `patches` (spec §D.1).
    ///
    /// Returns [`WireError::LengthExceedsU16`] on overflow; the caller falls
    /// back to an `Error` frame (see [`Self::try_build_init`] for the
    /// caller-contract rationale).
    pub(super) fn try_build_delta(
        &mut self,
        arena: &IRArena,
        patches: &[Patch],
        closures: &[flux_ir::ClosureIR],
    ) -> Result<Vec<u8>, WireError> {
        // The full arena string table is shipped on every Delta. String ids are
        // assigned densely *per compile* (flux_syntax::StringTable interns in
        // first-insertion order, not content-derived), so an edit that shifts
        // the table reassigns every id. A host that merges deltas into the table
        // it already holds would otherwise bind a stale id→text pair and render
        // wrong text. Shipping the whole table keeps the id→text mapping correct;
        // the scratch buffer (OPT-B) keeps this allocation-free after warm-up.
        let strings: Vec<(flux_syntax::StringId, String)> = arena
            .string_table()
            .iter()
            .map(|(id, text)| (id, text.to_owned()))
            .collect();
        let signal_meta = signal_meta_for(arena);
        // Set the ADR-0027 flag only when this frame actually carries metadata,
        // so hosts without the gate still read a valid (metadata-less) frame.
        let flags = if signal_meta.is_empty() {
            flux_ir_serde::FLAG_HAS_STRING_DELTA
        } else {
            flux_ir_serde::FLAG_HAS_STRING_DELTA | flux_ir_serde::FLAG_NODE_HAS_SIGNAL_DEPS
        };
        self.seq = self.seq.wrapping_add(1);
        let frame = Frame::delta(self.seq, flags, patches, &strings, closures, &signal_meta);
        frame.try_encode_into(&mut self.scratch)?;
        Ok(self.scratch.clone())
    }

    /// Rebuilds the `Init` frame from the retained good tree, for a
    /// (re)connecting host. Returns `None` before the first good compile.
    #[must_use]
    pub fn init_frame(&mut self) -> Option<Vec<u8>> {
        let (arena, closures, state_seed, component_names) = {
            let last = self.last_good.as_ref()?;
            // The retained closure table already includes the prop thunks (they
            // are folded in when the tree advances), so a reconnecting host gets
            // the same handler blob the original `Init` carried.
            (
                last.arena.clone(),
                last.closures.values().cloned().collect::<Vec<_>>(),
                last.state_seed.clone(),
                last.component_names.clone(),
            )
        };
        // Audit H14: on an encoder-overflow failure, ship an `Error` frame
        // instead of killing the pipeline thread. The `Error` frame's own
        // payload is a bounded short message, so it cannot itself fail to
        // encode.
        match self.try_build_init(&arena, &closures, &state_seed, &component_names) {
            Ok(bytes) => Some(bytes),
            Err(e) => {
                let diagnostic = Diagnostic::new(
                    format!(
                        "Init frame exceeds wire length limits: {e} — \
                         the project is too large for a single connection; \
                         split it into multiple components"
                    ),
                    None,
                );
                Some(self.error_frame(&diagnostic))
            }
        }
    }

    /// Builds an `Error` frame from `diagnostic` (spec §D.12.3).
    ///
    /// When the diagnostic carries a `Span` and the server still holds the source
    /// text for that file, an ADR-0057 `SourceExcerpt` (path:line:col + the
    /// offending line) is computed once here and shipped inline, so the host can
    /// render a snippet/caret without re-scanning source or a round-trip.
    pub fn error_frame(&mut self, diagnostic: &Diagnostic) -> Vec<u8> {
        self.seq = self.seq.wrapping_add(1);
        let excerpt = diagnostic
            .span
            .and_then(|span| self.sources.get(&span.file_id).map(|(_, src)| (span, src)))
            .and_then(|(span, src)| SourceExcerpt::from_span(span, src));
        Frame::error(self.seq, &diagnostic.message, diagnostic.span, excerpt).to_bytes()
    }
}

/// Builds the ADR-0027 (FA-IRWIRE) per-node `signal_meta` section for `arena`:
/// one [`NodeSignalMeta`] per node that carries `signal_deps` (T13), including
/// its optional `prop_thunk` (T14) and `prop_layout` (T14). Only nodes with
/// non-empty metadata are emitted, keeping the frame compact when no node reads
/// a signal.
///
/// The prop-thunk `ClosureRef` ships its content `hash` but no `bytecode_offset`:
/// hosts resolve thunk bytecode by hash from the frame's handler table (the
/// shared blob is sliced per-handler by the host), so the two native hosts
/// (iOS, Android) share one resolution rule and never drift (parity contract,
/// Appendix F). Emitting a `bytecode_offset` here would force offset-based
/// slicing and diverge from iOS.
fn signal_meta_for(arena: &IRArena) -> Vec<NodeSignalMeta> {
    let mut metas = Vec::new();
    for id in arena.all_ids() {
        let deps = arena.signal_deps_of(id);
        if deps.is_empty() {
            continue;
        }
        let thunk = arena.prop_thunk_of(id).cloned();
        let layout = arena.prop_layout_of(id).to_vec();
        let item_slot = arena.item_slot_of(id);
        metas.push(NodeSignalMeta {
            node_id: id,
            deps: deps.to_vec(),
            thunk,
            layout,
            item_slot,
        });
    }
    metas
}
