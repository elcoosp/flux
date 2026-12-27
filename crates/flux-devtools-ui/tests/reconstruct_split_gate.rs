//! FLUX-088 slice gate: `crates/flux-devtools-ui/src/time_travel/reconstruct.rs`
//! is split into single-responsibility modules (reconstruction + view-frame
//! model + tests).
//!
//! Plan (docs/issues/FLUX-088-split-oversized-files.md, Solution): "split each
//! file into single-responsibility modules (no `mod.rs` — AGENTS.md §2.1)"
//! with AGENTS.md §1.2 "No files longer than 300 lines." as the cap the
//! FLUX-087 gate enforces. The allowlist header pins the flip side: "Do NOT
//! add new paths here to silence the gate — fix the file instead."
//!
//! This gate pins the slice's acceptance criterion end to end:
//! 1. the split reconstruction module is back under the 300-line cap;
//! 2. it is not (and does not become) an active `ci-size-gate.allowlist`
//!    escape hatch — the fix is the split, not the allowlist;
//! 3. behavior is unchanged through the real seam — the public
//!    `flux_devtools_ui::time_travel` exports the timeline scrubber actually
//!    consumes (`reconstruct_state` / `apply_event` / `ReconstructedState` /
//!    `ViewFrame`), exercised with a real event replay (VM step → signal
//!    write → view create → view remove).

use std::path::PathBuf;

use flux_devtools_ui::time_travel::{
    ReconstructedState, ViewFrame, apply_event, reconstruct_state,
};
use flux_ir_serde::{EnrichedTelemetryEvent, Rect};
use flux_syntax::{EffectId, NodeId, SignalId, Value};

fn repo_root() -> PathBuf {
    let mut p = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    p.push("..");
    p.push("..");
    p
}

fn reconstruct_source_path() -> PathBuf {
    repo_root()
        .join("crates")
        .join("flux-devtools-ui")
        .join("src")
        .join("time_travel")
        .join("reconstruct.rs")
}

fn allowlist_path() -> PathBuf {
    repo_root().join("scripts").join("ci-size-gate.allowlist")
}

/// FLUX-088 / AGENTS.md §1.2: after the split, `reconstruct.rs` is the
/// reconstruction module and must sit under the same 300-line cap the
/// FLUX-087 gate enforces on every other non-allowlisted file.
#[test]
fn reconstruct_module_is_under_the_300_line_cap() {
    let text = std::fs::read_to_string(reconstruct_source_path())
        .expect("src/time_travel/reconstruct.rs must exist in flux-devtools-ui");
    let lines = text.lines().count();
    assert!(
        lines <= 300,
        "FLUX-088 gate: src/time_travel/reconstruct.rs still has {lines} lines \
         (cap 300) — split it into reconstruct/ single-responsibility modules"
    );
}

/// FLUX-088: "Adding an entry requires justification in the PR." Once this
/// slice lands, `reconstruct.rs` must not be (or become) an active allowlist
/// escape hatch — the gate fails if anyone ever silences it via the allowlist.
#[test]
fn reconstruct_is_not_allowlisted() {
    let text = std::fs::read_to_string(allowlist_path()).expect("allowlist must exist");
    let active = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .any(|line| line == "crates/flux-devtools-ui/src/time_travel/reconstruct.rs");
    assert!(
        !active,
        "FLUX-088 gate: crates/flux-devtools-ui/src/time_travel/reconstruct.rs \
         is exempt in scripts/ci-size-gate.allowlist — fix the file (split it) \
         instead of allowlisting it"
    );
}

/// A VM-step telemetry event with one non-null register.
fn vm_step(offset: u32, reg0: i64) -> EnrichedTelemetryEvent {
    EnrichedTelemetryEvent::VmStep {
        bytecode_offset: offset,
        opcode: 0x02,
        registers: Box::new(std::array::from_fn(|i| {
            if i == 0 {
                Value::Int(reg0)
            } else {
                Value::Null
            }
        })),
        gas_remaining: 50,
        source_span: None,
    }
}

/// A signal-write telemetry event with an effect-trigger list.
fn signal_write(id: u32, value: i64, effects: &[u32]) -> EnrichedTelemetryEvent {
    EnrichedTelemetryEvent::SignalWrite {
        signal_id: SignalId::from(id),
        old_value: Value::Null,
        new_value: Value::Int(value),
        triggered_effect_ids: effects.iter().map(|e| EffectId::from(*e)).collect(),
        source_span: None,
    }
}

/// A view-create (`mutation_kind` 0) telemetry event with a measured rect.
fn view_create(node: u32, parent: u32, name: &str) -> EnrichedTelemetryEvent {
    EnrichedTelemetryEvent::ViewMutation {
        node_id: NodeId::from(node),
        native_view_id: 0,
        parent_id: NodeId::from(parent),
        mutation_kind: 0,
        frame: Some(Rect {
            x: 0.0,
            y: 0.0,
            width: 10.0,
            height: 10.0,
        }),
        source_span: None,
        component_name: name.to_string(),
    }
}

/// A view-remove (`mutation_kind` 1) telemetry event.
fn view_remove(node: u32) -> EnrichedTelemetryEvent {
    EnrichedTelemetryEvent::ViewMutation {
        node_id: NodeId::from(node),
        native_view_id: 0,
        parent_id: NodeId::from(0u32),
        mutation_kind: 1,
        frame: None,
        source_span: None,
        component_name: "Test".to_string(),
    }
}

/// The real seam: the exact export set `mod.rs` re-exports to the timeline
/// scrubber, driven through a full replay — VM step, signal write with
/// effects, view create, view remove — and the in-place `apply_event` path.
#[test]
fn public_seam_replays_a_real_event_timeline() {
    let events = [
        vm_step(10, 7),
        signal_write(1, 100, &[4, 5]),
        view_create(5, 0, "Column"),
        view_create(6, 5, "Text"),
        view_remove(5),
    ];

    // Fold replay: the last VM step wins, the last signal value wins, the
    // removed subtree disappears, and the reactivity edge is recorded.
    let state = reconstruct_state(&ReconstructedState::base(), &events);
    assert_eq!(state.bytecode_offset, Some(10));
    assert_eq!(state.registers[0], Value::Int(7));
    assert_eq!(state.gas_remaining, Some(50));
    let (id, value) = state.signals.first().expect("signal 1 recorded").clone();
    assert_eq!(id, SignalId::from(1u32));
    assert_eq!(value, Value::Int(100));
    assert_eq!(state.view_frames.len(), 1, "node 5 removed, node 6 kept");
    let kept = &state.view_frames[0];
    assert_eq!(kept.node_id, NodeId::from(6u32));
    assert_eq!(kept.parent_id, NodeId::from(5u32));
    assert_eq!(
        kept.component_name.as_deref(),
        Some("Text"),
        "the component name travels with the event"
    );
    let frame_rect = kept.frame.expect("create events carry a rect");
    assert_eq!(
        frame_rect,
        Rect {
            x: 0.0,
            y: 0.0,
            width: 10.0,
            height: 10.0,
        }
    );
    let readers = state
        .signal_edges
        .iter()
        .find(|(id, _)| *id == SignalId::from(1u32))
        .map(|(_, e)| e.clone())
        .expect("reactivity edge for signal 1");
    assert_eq!(readers, vec![EffectId::from(4u32), EffectId::from(5u32)]);

    // In-place replay: `apply_event` on a base state must produce the same
    // result as the fold (the scrubber relies on this equivalence).
    let mut in_place = ReconstructedState::base();
    for event in &events {
        apply_event(&mut in_place, event);
    }
    assert_eq!(state, in_place, "fold and in-place replay must agree");
}

/// The scrubber also reads `ViewFrame` directly when it already holds one
/// (the `push_view_frame` ingest path) — the model type must stay reachable
/// and constructible through the public seam.
#[test]
fn public_seam_exposes_view_frame_model() {
    let frame = ViewFrame {
        node_id: NodeId::from(1u32),
        parent_id: NodeId::from(0u32),
        frame: None,
        component_name: Some(std::sync::Arc::from("Button")),
    };
    assert_eq!(frame.node_id, NodeId::from(1u32));
    assert!(frame.frame.is_none(), "host may not measure geometry");
    assert_eq!(frame.component_name.as_deref(), Some("Button"));
}
