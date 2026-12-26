//! The ADR-0027 Phase-2 dispatch half of the pipeline: the signal→node
//! dependency index and the minimal-patch `Delta` a host dispatch report
//! produces.
//!
//! Split out of the former 1813-line `pipeline.rs` (FLUX-088). The released
//! patch set is addressed only to `dependents[written]` — the
//! `|dependents[S]|-bounded` patch the ADR promises — and the delta ships only
//! the strings and closures the patch stream actually references (audit H14 /
//! perf audit).

use flux_ir_serde::{Frame, WireError};
use flux_syntax::{HandlerId, NodeRef, Patch, StringId, Value};

use super::Pipeline;
use crate::dispatch::{DependencyIndex, DispatchReport, NodeSignalDeps, emit_minimal_updates};
use crate::error::Diagnostic;

impl Pipeline {
    /// Injects the per-node `signal_deps` for the current tree (ADR-0027 Phase 2).
    ///
    /// The lowered IR (FA-IRWIRE, T13) will eventually carry `signal_deps` on
    /// every node; until then the server-side index is fed by this method, which
    /// the file-watch path and the integration harness both call. Passing `None`
    /// clears the dependency data and forces the server back to coarse-frame
    /// behaviour (the degradation path). The index is rebuilt immediately so a
    /// subsequent [`handle_dispatch_report`](Self::handle_dispatch_report) sees
    /// the new mapping.
    pub fn set_signal_deps(&mut self, deps: Option<Vec<NodeSignalDeps>>) {
        self.signal_deps = deps;
        self.rebuild_index();
    }

    /// Rebuilds the reverse index from the lowered tree's real `signal_deps`
    /// (FA-IRWIRE T13), or from the injected set when one was supplied via
    /// [`set_signal_deps`](Self::set_signal_deps) (legacy / test hook). When no
    /// dependency data is available the index is cleared and the server
    /// degrades to coarse-frame behaviour.
    pub(super) fn rebuild_index(&mut self) {
        // Prefer the injected set (test harness / file-watch path); otherwise
        // derive from the retained lowered tree's per-node `signal_deps_of`.
        if let Some(deps) = &self.signal_deps {
            self.index.rebuild(deps);
        } else if let Some(last) = &self.last_good {
            let deps: Vec<NodeSignalDeps> = last
                .arena
                .all_ids()
                .filter_map(|id| {
                    let deps = last.arena.signal_deps_of(id);
                    if deps.is_empty() {
                        None
                    } else {
                        Some(NodeSignalDeps {
                            id,
                            signal_deps: deps.to_vec(),
                        })
                    }
                })
                .collect();
            self.index.rebuild(&deps);
        } else {
            self.index = DependencyIndex::default();
            return;
        }
        tracing::debug!(
            edges = self.index.edge_count(),
            active = self.index.is_active(),
            "rebuilt signal→node dependency index"
        );
    }

    /// Handles a host dispatch report, returning the minimal `Delta` frame to
    /// ship, or `None` when the report should not produce a server patch.
    ///
    /// Returns `None` in two cases, both of which mean "the caller must not ship
    /// a minimal patch":
    /// * the index is inactive (no `signal_deps` in the tree) — degrade to the
    ///   coarse-frame path;
    /// * the written signal has no dependents — zero patches would be sent, and
    ///   the ADR-0027 `noop_dispatch` budget requires *nothing* to leave the
    ///   server.
    ///
    /// The released patch set is addressed only to `dependents[written]`; nodes
    /// outside that set receive nothing (the bounded-by-`|dependents[S]|`
    /// guarantee).
    #[must_use]
    pub fn handle_dispatch_report(&mut self, report: DispatchReport) -> Option<Vec<u8>> {
        let last = self.last_good.as_ref()?;
        let arena = &last.arena;
        let written = report.written;
        match emit_minimal_updates(written, arena, &self.index) {
            Ok(patches) if patches.is_empty() => None,
            Ok(patches) => {
                // Audit H14: on encoder overflow, ship an `Error` frame
                // addressed to the same seq. The host will log it and skip
                // the reconcile rather than the server losing the thread.
                let frame = match self.try_build_dispatch_delta(&patches) {
                    Ok(b) => b,
                    Err(e) => {
                        let diag = Diagnostic::new(
                            format!(
                                "dispatch delta exceeds wire length limits: {e} \
                                 (handler {:?}, {} patch(es))",
                                report.handler_id,
                                patches.len()
                            ),
                            None,
                        );
                        self.error_frame(&diag)
                    }
                };
                tracing::debug!(
                    handler = ?report.handler_id,
                    written = written,
                    patches = patches.len(),
                    "emitted minimal-patch delta for dispatch"
                );
                Some(frame)
            }
            // Inactive index (no signal_deps yet) → fall back to coarse frame.
            Err(_) => None,
        }
    }

    /// Builds a `Delta` frame carrying `patches`, addressed from the report.
    ///
    /// Audit fix (perf): the previous version shipped the *entire* arena string
    /// table plus *every* closure in the program on every dispatch — a single
    /// button tap cost O(whole program) bytes on the wire and O(whole program)
    /// host decode time, undermining the "milliseconds hot loop" for any real
    /// project. Walk the patch stream once and ship only the strings and
    /// closures it actually references: a typical dispatch delta touches a
    /// handful of strings (the props it updates) and zero closures (dispatch
    /// never introduces new handlers). This is the "|dependents[S]|-bounded
    /// patch" the ADR-0027 promise advertises.
    fn try_build_dispatch_delta(&mut self, patches: &[Patch]) -> Result<Vec<u8>, WireError> {
        let (want_strings, want_handlers) = match self.last_good.as_ref() {
            Some(last) => referenced_strings_and_handlers(patches, last.arena.string_table()),
            None => (Default::default(), Default::default()),
        };
        let strings: Vec<(StringId, String)> = self
            .last_good
            .as_ref()
            .map(|last| {
                last.arena
                    .string_table()
                    .iter()
                    .filter(|(id, _)| want_strings.contains(id))
                    .map(|(id, text)| (id, text.to_owned()))
                    .collect()
            })
            .unwrap_or_default();
        let closures: Vec<flux_ir::ClosureIR> = self
            .last_good
            .as_ref()
            .map(|last| {
                last.closures
                    .iter()
                    .filter(|(id, _)| want_handlers.contains(id))
                    .map(|(_, c)| c.clone())
                    .collect()
            })
            .unwrap_or_default();
        self.seq = self.seq.wrapping_add(1);
        Frame::delta(
            self.seq,
            flux_ir_serde::FLAG_HAS_STRING_DELTA,
            patches,
            &strings,
            &closures,
            &[],
        )
        .try_to_bytes()
    }
}

/// Walks a `Patch` stream and collects every `StringId` and `HandlerId` it
/// actually references. Used by the dispatch-delta path to ship only the
/// strings/closures the host needs to apply the stream, instead of the whole
/// program on every tap.
///
/// The walk is total over the public `Patch` and `Value` variants; a wildcard
/// arm future-proofs it against new variants that carry no strings/handlers.
fn referenced_strings_and_handlers(
    patches: &[Patch],
    _string_table: &flux_syntax::StringTable,
) -> (
    std::collections::HashSet<StringId>,
    std::collections::HashSet<HandlerId>,
) {
    let mut strings = std::collections::HashSet::new();
    let mut handlers = std::collections::HashSet::new();
    for p in patches {
        match p {
            Patch::Replace { node, .. } | Patch::Insert { node, .. } => {
                walk_node(node, &mut strings, &mut handlers);
            }
            Patch::Update { props_diff, .. } => {
                for (_, v) in &props_diff.changes {
                    walk_value(v, &mut strings, &mut handlers);
                }
            }
            Patch::Handler { id, .. } => {
                handlers.insert(*id);
            }
            Patch::Remove { .. } | Patch::Reorder { .. } => {}
            _ => {}
        }
    }
    (strings, handlers)
}

/// Collects the string/handler ids one `Value` literal references.
fn walk_value(
    v: &Value,
    strings: &mut std::collections::HashSet<StringId>,
    handlers: &mut std::collections::HashSet<HandlerId>,
) {
    match v {
        Value::Str(id) => {
            strings.insert(*id);
        }
        Value::HandlerRef(h) => {
            handlers.insert(*h);
        }
        Value::List(items) => {
            for item in items {
                walk_value(item, strings, handlers);
            }
        }
        Value::Record(fields) => {
            for (_, val) in fields {
                walk_value(val, strings, handlers);
            }
        }
        Value::Int(_) | Value::Float(_) | Value::Bool(_) | Value::Null => {}
        // `Value` is `#[non_exhaustive]`; a wildcard arm future-proofs
        // this walker against new variants that carry no string/handler
        // references.
        _ => {}
    }
}

/// Collects the string/handler ids one node's props and handlers reference.
fn walk_node(
    n: &NodeRef,
    strings: &mut std::collections::HashSet<StringId>,
    handlers: &mut std::collections::HashSet<HandlerId>,
) {
    for (_, v) in n.props.fields() {
        walk_value(v, strings, handlers);
    }
    for h in &n.handlers {
        handlers.insert(*h);
    }
}
