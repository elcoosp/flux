//! Reconstruction unit tests, moved verbatim from the monolith (FLUX-088).

use super::*;
use flux_ir_serde::Rect;
use flux_syntax::{EffectId, NodeId, SignalId};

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

fn signal_write(id: u32, value: i64) -> EnrichedTelemetryEvent {
    EnrichedTelemetryEvent::SignalWrite {
        signal_id: SignalId::from(id),
        old_value: Value::Null,
        new_value: Value::Int(value),
        triggered_effect_ids: vec![EffectId::from(0u32)],
        source_span: None,
    }
}

fn signal_write_with_effects(id: u32, value: i64, effects: &[u32]) -> EnrichedTelemetryEvent {
    EnrichedTelemetryEvent::SignalWrite {
        signal_id: SignalId::from(id),
        old_value: Value::Null,
        new_value: Value::Int(value),
        triggered_effect_ids: effects.iter().map(|e| EffectId::from(*e)).collect(),
        source_span: None,
    }
}

fn view_layout(node: u32, w: f64) -> EnrichedTelemetryEvent {
    EnrichedTelemetryEvent::ViewMutation {
        node_id: NodeId::from(node),
        native_view_id: 0,
        parent_id: NodeId::from(0u32),
        mutation_kind: 3,
        frame: Some(Rect {
            x: 0.0,
            y: 0.0,
            width: w,
            height: w,
        }),
        source_span: None,
        component_name: "Test".to_string(),
    }
}

#[test]
fn replay_updates_registers_and_ip() {
    let events = vec![vm_step(10, 7), vm_step(14, 9)];
    let state = reconstruct_state(&ReconstructedState::base(), &events);
    assert_eq!(state.bytecode_offset, Some(14));
    assert_eq!(state.opcode, Some(0x02));
    assert_eq!(state.gas_remaining, Some(50));
    assert_eq!(state.registers[0], Value::Int(9));
}

#[test]
fn replay_accumulates_signals() {
    let events = vec![
        signal_write(1, 100),
        signal_write(2, 200),
        signal_write(1, 150),
    ];
    let state = reconstruct_state(&ReconstructedState::base(), &events);
    // Signal 1 was written twice; the last value wins.
    assert_eq!(state.signals.len(), 2);
    let s1 = state
        .signals
        .iter()
        .find(|(id, _)| *id == SignalId::from(1u32))
        .map(|(_, v)| v.clone())
        .unwrap();
    assert_eq!(s1, Value::Int(150));
}

#[test]
fn replay_tracks_signal_dependency_edges() {
    let events = vec![
        signal_write(1, 100),
        signal_write(2, 200),
        // A write to signal 1 triggers effects 4 and 5 (they read signal 1).
        signal_write_with_effects(1, 150, &[4, 5]),
    ];
    let state = reconstruct_state(&ReconstructedState::base(), &events);
    let edges_1 = state
        .signal_edges
        .iter()
        .find(|(id, _)| *id == SignalId::from(1u32))
        .map(|(_, e)| e.clone())
        .unwrap_or_default();
    assert_eq!(edges_1, vec![EffectId::from(4u32), EffectId::from(5u32)]);
    // Signal 2 was written by the `signal_write` helper, which carries one
    // dependent effect (id 0).
    assert!(
        state
            .signal_edges
            .iter()
            .find(|(id, _)| *id == SignalId::from(2u32))
            .map(|(_, e)| e == &vec![EffectId::from(0u32)])
            .unwrap_or(false)
    );
}

#[test]
fn replay_keeps_per_signal_reader_sets() {
    // Each signal is its own graph node: its reader set must not bleed into
    // another signal's edge. Pins the "node per signal, edge per dependency"
    // contract from FLUX-058 user story 2.
    let events = vec![
        signal_write_with_effects(1, 10, &[1, 2]),
        signal_write_with_effects(3, 30, &[7, 8, 9]),
        signal_write_with_effects(1, 11, &[1, 2, 3]),
    ];
    let state = reconstruct_state(&ReconstructedState::base(), &events);
    // Latest write to signal 1 carries readers [1,2,3].
    let readers_1 = state
        .signal_edges
        .iter()
        .find(|(id, _)| *id == SignalId::from(1u32))
        .map(|(_, e)| e.clone())
        .unwrap();
    assert_eq!(
        readers_1,
        vec![
            EffectId::from(1u32),
            EffectId::from(2u32),
            EffectId::from(3u32)
        ]
    );
    // Signal 3 keeps its own, independent reader set.
    let readers_3 = state
        .signal_edges
        .iter()
        .find(|(id, _)| *id == SignalId::from(3u32))
        .map(|(_, e)| e.clone())
        .unwrap();
    assert_eq!(
        readers_3,
        vec![
            EffectId::from(7u32),
            EffectId::from(8u32),
            EffectId::from(9u32)
        ]
    );
}

#[test]
fn replay_tracks_view_frames_and_removal() {
    let mut events = vec![view_layout(5, 10.0), view_layout(6, 20.0)];
    events.push(EnrichedTelemetryEvent::ViewMutation {
        node_id: NodeId::from(5u32),
        native_view_id: 0,
        parent_id: NodeId::from(0u32),
        mutation_kind: 1, // Remove
        frame: None,
        source_span: None,
        component_name: "Test".to_string(),
    });
    let state = reconstruct_state(&ReconstructedState::base(), &events);
    assert_eq!(state.view_frames.len(), 1);
    assert!(
        state
            .view_frames
            .iter()
            .all(|vf| vf.node_id != NodeId::from(5u32))
    );
}

#[test]
fn replay_is_deterministic() {
    let events = vec![vm_step(2, 3), signal_write(1, 42)];
    let a = reconstruct_state(&ReconstructedState::base(), &events);
    let b = reconstruct_state(&ReconstructedState::base(), &events);
    assert_eq!(a, b);
}

#[test]
fn partial_replay_from_base_is_stable() {
    // Reconstructing up to index 1 from base must equal replaying only the
    // first event.
    let events = [vm_step(2, 3), signal_write(1, 42), vm_step(8, 9)];
    let full = reconstruct_state(&ReconstructedState::base(), &events[..2]);
    let partial = reconstruct_state(&ReconstructedState::base(), &events[..1]);
    assert_eq!(partial.bytecode_offset, Some(2));
    assert_eq!(full.bytecode_offset, Some(2));
    assert_eq!(full.signals.len(), 1);
}
