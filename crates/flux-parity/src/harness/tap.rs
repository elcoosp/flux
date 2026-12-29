//! The synthetic-tap half of the headless harness (FLUX-034).
//!
//! A tap dispatches the REAL handler bytecode the lowering compiled: the verb
//! resolves through the canonical [`flux_ir::prop_index_for_name`] mapping,
//! the tapped node's `Value::HandlerRef` prop names the [`HandlerId`], and the
//! closure's bytes run on the reference VM against the real signal cells.

use flux_syntax::{HandlerId, PropIdx, SignalId, Value};
use flux_vm_ref::{SignalStore, run};

use super::ComponentUnderTest;

/// Error raised while dispatching a synthetic tap or resolving a signal name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TapError(pub String);

impl std::fmt::Display for TapError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "tap error: {}", self.0)
    }
}

impl std::error::Error for TapError {}

/// The result of one synthetic tap: which handler ran and which cells it wrote.
#[derive(Clone, Debug)]
pub struct TapReport {
    /// The handler closure that was dispatched.
    pub handler: HandlerId,
    /// Signal cells the handler wrote, in write order.
    pub written: Vec<(SignalId, Value)>,
}

impl ComponentUnderTest {
    /// Dispatches a synthetic tap on the first node named `node` whose `verb`
    /// prop binds a handler (e.g. `tap("Button", "onPress")`).
    ///
    /// The verb resolves through the REAL canonical verb→prop-index mapping
    /// ([`flux_ir::prop_index_for_name`]) and the dispatched bytes are the REAL
    /// handler bytecode the lowering compiled — the same bytes the dev server
    /// ships on the wire. Repeated taps thread cell state: each dispatch reads
    /// what the previous one wrote.
    ///
    /// # Errors
    ///
    /// Returns [`TapError`] when no node carries `node`, when the node does not
    /// bind `verb`, or when the handler faults on the reference VM.
    pub fn tap(&mut self, node: &str, verb: &str) -> Result<TapReport, TapError> {
        let handler = self.resolve_tap_handler(node, verb)?;
        let closure = self.lowered.closure(handler).ok_or_else(|| {
            TapError(format!(
                "handler {handler} is referenced by `{node}.{verb}` but has no compiled closure"
            ))
        })?;
        let outcome = run(
            &closure.bytecode,
            &mut self.signals,
            self.lowered.arena.string_table(),
            Value::Null,
        )
        .map_err(|e| TapError(format!("`{node}.{verb}` faulted on the reference VM: {e}")))?;
        Ok(TapReport {
            handler,
            written: outcome.signals,
        })
    }

    /// Reads a signal cell by the name the author wrote (`count`, not its id).
    ///
    /// # Errors
    ///
    /// Returns [`TapError`] when `name` matches no declaration, or when it is
    /// ambiguous (two different cells share the name).
    pub fn signal(&self, name: &str) -> Result<Option<Value>, TapError> {
        let id = self.resolve_signal_id(name)?;
        Ok(self.signals.read(id))
    }

    /// Resolves a node name + canonical verb to the `HandlerId` bound at that
    /// prop. The first node (in arena order) that both matches `node` and binds
    /// a handler at `verb` wins.
    fn resolve_tap_handler(&self, node: &str, verb: &str) -> Result<HandlerId, TapError> {
        let verb_idx: PropIdx = flux_ir::prop_index_for_name(verb);
        let mut node_seen = false;
        for id in self.lowered.arena.all_ids() {
            let Some(view) = self.lowered.arena.get(id) else {
                continue;
            };
            if self.node_name(view.component_id()) != node {
                continue;
            }
            node_seen = true;
            for (idx, value) in view.props().fields() {
                if *idx == verb_idx {
                    if let Value::HandlerRef(handler) = value {
                        return Ok(*handler);
                    }
                }
            }
        }
        if node_seen {
            Err(TapError(format!("node `{node}` has no `{verb}` handler")))
        } else {
            Err(TapError(format!(
                "no node named `{node}` in the lowered tree"
            )))
        }
    }

    /// Resolves a user-written signal name to its allocated id through the
    /// lowering's named declarations.
    fn resolve_signal_id(&self, name: &str) -> Result<SignalId, TapError> {
        let matches: Vec<SignalId> = self
            .lowered
            .signal_decls
            .iter()
            .filter(|(declared, _)| declared == name)
            .map(|(_, sig)| *sig)
            .collect();
        match matches.as_slice() {
            [] => Err(TapError(format!(
                "no signal named `{name}` in the lowered program"
            ))),
            [id] => Ok(*id),
            _ => Err(TapError(format!(
                "signal name `{name}` is ambiguous: {} distinct cells declare it",
                matches.len()
            ))),
        }
    }

    /// Resolves a component/primitive name from the interning table.
    fn node_name(&self, id: flux_syntax::ComponentId) -> &str {
        self.lowered
            .component_names
            .iter()
            .find(|(cid, _)| *cid == id)
            .map(|(_, name)| name.as_str())
            .unwrap_or("")
    }
}
