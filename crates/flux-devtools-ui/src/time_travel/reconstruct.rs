//! Time-travel state reconstruction (ADR-0042).
//!
//! Given a base snapshot and the telemetry events since it, [`reconstruct_state`]
//! replays the events through a pure, allocation-light simulator to rebuild the
//! full DevTools state at any point in the timeline. Replay is deterministic so
//! scrubbing always yields the same result for a given index.
//!
//! Split into single-responsibility modules (FLUX-088): the view-frame model
//! lives in [`frame`]; this file owns the replay fold.

use flux_ir_serde::EnrichedTelemetryEvent;
use flux_syntax::{EffectId, SignalId, Value};

pub use frame::ViewFrame;

mod frame;
#[cfg(test)]
mod tests;

/// The reconstructed VM register view at a point in time.
pub type Registers = Box<[Value; 16]>;

/// Reconstructed DevTools state for a single timeline position.
#[derive(Clone, Debug, PartialEq)]
pub struct ReconstructedState {
    /// VM instruction pointer (bytecode offset), if known.
    pub bytecode_offset: Option<u32>,
    /// Current opcode at the instruction pointer.
    pub opcode: Option<u8>,
    /// VM register bank (r0–r15).
    pub registers: Registers,
    /// Remaining gas.
    pub gas_remaining: Option<u32>,
    /// Signal cell values keyed by [`SignalId`].
    pub signals: Vec<(SignalId, Value)>,
    /// Native view nodes in the live component tree. The rect is `None` when the
    /// host knows the node exists but cannot measure its geometry (the host crate
    /// is Android-free and drives in-memory adapter views, so pixel rects are
    /// only available in the platform shell — see ADR-0048). We still record node
    /// presence so the component tree renders the live node graph.
    pub view_frames: Vec<ViewFrame>,
    /// Reactive dependency edges: for each written signal, the effect IDs that
    /// re-run when it changes (PRD-P user story 2 — "what reads" a signal). The
    /// signal-graph view renders these so a developer can see reactivity the way
    /// the VM actually works.
    pub signal_edges: Vec<(SignalId, Vec<EffectId>)>,
}

impl ReconstructedState {
    /// The base (empty) state the timeline anchors to.
    #[must_use]
    pub fn base() -> Self {
        Self {
            bytecode_offset: None,
            opcode: None,
            registers: Box::new(std::array::from_fn(|_| Value::Null)),
            gas_remaining: None,
            signals: Vec::new(),
            view_frames: Vec::new(),
            signal_edges: Vec::new(),
        }
    }
}

/// Replays `events` (each an [`EnrichedTelemetryEvent`]) onto `base`, returning
/// the state at the end of the slice.
///
/// `base` is the nearest base snapshot at or before the target index (ADR-0042
/// §2). The fold is pure: it never touches I/O and allocates only the
/// reconstructed collections, so it is cheap to run on every scrub frame and is
/// unit-tested without a display.
#[must_use]
pub fn reconstruct_state(
    base: &ReconstructedState,
    events: &[EnrichedTelemetryEvent],
) -> ReconstructedState {
    let mut state = base.clone();
    for event in events {
        apply_event(&mut state, event);
    }
    state
}

/// Applies one telemetry event to `state` **in place**.
///
/// Audit fix (perf): extracted from `reconstruct_state`, which used to start
/// with `base.clone()` on every call. That made `state_at(i)` O(n²) — a
/// scrub to index i re-cloned the whole reconstructed state i times. This
/// function performs no allocation beyond what the mutated fields require,
/// so a linear replay over N events touches the state once per event.
pub fn apply_event(state: &mut ReconstructedState, event: &EnrichedTelemetryEvent) {
    match event {
        EnrichedTelemetryEvent::VmStep {
            bytecode_offset,
            opcode,
            registers,
            gas_remaining,
            ..
        } => {
            state.bytecode_offset = Some(*bytecode_offset);
            state.opcode = Some(*opcode);
            state.registers = registers.clone();
            state.gas_remaining = Some(*gas_remaining);
        }
        EnrichedTelemetryEvent::SignalWrite {
            signal_id,
            new_value,
            triggered_effect_ids,
            ..
        } => {
            upsert(&mut state.signals, *signal_id, new_value.clone());
            // Record the reactivity edge: effects that re-run when this
            // signal changes (PRD-P user story 2).
            upsert(
                &mut state.signal_edges,
                *signal_id,
                triggered_effect_ids.clone(),
            );
        }
        EnrichedTelemetryEvent::ViewMutation {
            node_id,
            parent_id,
            frame,
            mutation_kind,
            component_name,
            ..
        } => {
            if *mutation_kind == 1 {
                // Remove (mutation_kind 1): drop the node if present.
                state.view_frames.retain(|vf| vf.node_id != *node_id);
            } else {
                // Create/update: record node presence (and its parent link so
                // the DevTools can rebuild the hierarchy). The rect is `None`
                // when the host cannot measure geometry (the host crate is
                // Android-free and drives in-memory adapter views); we still
                // track the node so the component tree shows the live graph.
                // The component name travels with the event so the tree reads
                // as `Column`/`Button`/… instead of bare node ids.
                let entry = ViewFrame {
                    node_id: *node_id,
                    parent_id: *parent_id,
                    frame: *frame,
                    component_name: Some(std::sync::Arc::from(component_name.as_str())),
                };
                if let Some(existing) = state
                    .view_frames
                    .iter_mut()
                    .find(|vf| vf.node_id == *node_id)
                {
                    *existing = entry;
                } else {
                    state.view_frames.push(entry);
                }
            }
        }
        EnrichedTelemetryEvent::HandlerInvocation { is_start: true, .. } => {
            // A running handler implies the VM is mid-execution; a finished
            // handler with no pending start leaves pause state unchanged.
            // (audit: no-op assignment removed; `paused` field deleted)
        }
        // Future (non-exhaustive) variants: ignored for reconstruction.
        _ => {}
    }
}

/// Inserts or updates `value` for `key` in `vec`, preserving order.
fn upsert<K: PartialEq, V: Clone>(vec: &mut Vec<(K, V)>, key: K, value: V) {
    if let Some(slot) = vec.iter_mut().find(|(k, _)| *k == key) {
        slot.1 = value;
    } else {
        vec.push((key, value));
    }
}
