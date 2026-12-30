//! Session-scope unit tests for the DevTools state machine (FLUX-088 slice
//! 15 split; moved verbatim from the pre-split `state.rs` test module).
//! `checkpoint_correctness`, multi-device sessions and the eviction cap live
//! here; the ingest/inspector/pane tests are in `tests.rs`. The split itself
//! is pinned end-to-end by `crates/flux-devtools-ui/tests/state_split_gate.rs`.

use super::session::CHECKPOINT_INTERVAL;
use super::*;
use crate::time_travel::{ReconstructedState, apply_event};
use flux_ir_serde::EnrichedTelemetryEvent;
use flux_syntax::Value;

fn step(offset: u32) -> EnrichedTelemetryEvent {
    EnrichedTelemetryEvent::VmStep {
        bytecode_offset: offset,
        opcode: 0x03,
        registers: Box::new(std::array::from_fn(|_| Value::Null)),
        gas_remaining: 10,
        source_span: None,
    }
}

/// Audit regression (checkpointing): a deep scrub to index `i` must return
/// the same reconstructed state as a from-scratch replay of the first
/// `i + 1` events. Exercises the checkpoint-eviction path with more events
/// than `CHECKPOINT_INTERVAL` and probes several target indexes: an early
/// one before the first checkpoint, one exactly at a checkpoint boundary,
/// and one deep enough that a stale checkpoint would give the wrong answer.
#[test]
fn checkpoint_correctness() {
    let state = DevToolsState::new();
    let n = (CHECKPOINT_INTERVAL as usize) * 3 + 7;
    for i in 0..n {
        state.handle_telemetry(step((i as u32) * 4));
    }

    // Push enough events that the state's own `apply_event` fold reaches
    // each target, then compare against `state_at`.
    for &target in &[
        0usize,                           // before first checkpoint
        CHECKPOINT_INTERVAL as usize - 1, // last event before first cp
        CHECKPOINT_INTERVAL as usize,     // right after first cp
        CHECKPOINT_INTERVAL as usize * 2, // second cp
        n - 1,                            // deep — would fail if any cp stale
    ] {
        // From-scratch replay.
        let mut expected = ReconstructedState::base();
        {
            // After the per-session refactor, timelines live on the effective
            // session; grab the anonymous session for this synthetic test.
            let sessions = state.sessions.read();
            let tl = sessions.get(&state.effective_host_key()).expect("session");
            let tl = &tl.timeline;
            for i in 0..=target {
                let e = tl.snapshot_at(i).expect("event exists");
                apply_event(&mut expected, e);
            }
        }
        let got = state.state_at(target).expect("target in range");
        assert_eq!(
            got.bytecode_offset, expected.bytecode_offset,
            "bytecode_offset mismatch at {target}"
        );
        assert_eq!(
            got.gas_remaining, expected.gas_remaining,
            "gas mismatch at {target}"
        );
        assert_eq!(
            got.signals, expected.signals,
            "signals mismatch at {target}"
        );
        assert_eq!(
            got.view_frames.len(),
            expected.view_frames.len(),
            "view frame count mismatch at {target}"
        );
    }
}

#[test]
fn two_hosts_make_two_sessions() {
    // No source discriminator exists on the wire yet (ADR-0039 extension),
    // so events route to the most-recently-announced host. Announcing A,
    // feeding A-events, then announcing B and feeding B-events must yield
    // two independent sessions with their own timelines.
    let state = DevToolsState::new();
    state.set_host(HostInfo {
        platform: "ios".into(),
        device: "iPhone17,1".into(),
        capabilities: Vec::new(),
    });
    state.handle_telemetry(step(4));
    state.handle_telemetry(step(8));

    state.set_host(HostInfo {
        platform: "android".into(),
        device: "Pixel 8".into(),
        capabilities: Vec::new(),
    });
    state.handle_telemetry(step(20));

    // Audit: the previous `session_count()` / `session_keys()` accessors
    // were dead wiring (only used by this test). The following
    // `session_state(&…)` lookups already prove both sessions were
    // created with their own timelines, so the removed assertions were
    // redundant.

    let ios_key = HostKey::from_host(&HostInfo {
        platform: "ios".into(),
        device: "iPhone17,1".into(),
        capabilities: Vec::new(),
    });
    let ios = state.session_state(&ios_key).expect("ios session present");
    assert_eq!(ios.timeline_len(), 2);
    assert_eq!(ios.vm_state().bytecode_offset, Some(8));

    let android_key = HostKey::from_host(&HostInfo {
        platform: "android".into(),
        device: "Pixel 8".into(),
        capabilities: Vec::new(),
    });
    let android = state
        .session_state(&android_key)
        .expect("android session present");
    assert_eq!(android.timeline_len(), 1);
    assert_eq!(android.vm_state().bytecode_offset, Some(20));
}

/// Regression (round 7): `set_host` must evict the oldest session once
/// the cap is exceeded, so a client cycling through many distinct host
/// identities cannot grow `sessions` without bound. The active (most
/// recent) session is always retained.
#[test]
fn sessions_are_capped_and_evict_oldest() {
    let state = DevToolsState::new();
    // Announce 20 distinct hosts (> MAX_SESSIONS). Each gets its own key.
    for i in 0..20u32 {
        state.set_host(HostInfo {
            platform: "ios".into(),
            device: format!("Device-{i}"),
            capabilities: Vec::new(),
        });
    }
    // Exactly MAX_SESSIONS retained.
    let keys = state.host_keys();
    assert_eq!(
        keys.len(),
        16,
        "sessions must be capped at MAX_SESSIONS; got {}",
        keys.len(),
    );
    // The most-recent host is present (never evicted as the active one).
    let newest = HostKey::from_host(&HostInfo {
        platform: "ios".into(),
        device: "Device-19".into(),
        capabilities: Vec::new(),
    });
    assert!(
        state.session_state(&newest).is_some(),
        "the active (most-recent) session must survive eviction",
    );
    // The oldest host was dropped.
    let oldest = HostKey::from_host(&HostInfo {
        platform: "ios".into(),
        device: "Device-0".into(),
        capabilities: Vec::new(),
    });
    assert!(
        state.session_state(&oldest).is_none(),
        "the oldest session must be evicted first",
    );
}

/// Re-announcing an existing host refreshes (does not duplicate) its
/// session and promotes it to most-recent.
#[test]
fn set_host_is_idempotent_for_an_existing_key() {
    let state = DevToolsState::new();
    let host = HostInfo {
        platform: "ios".into(),
        device: "iPhone17,1".into(),
        capabilities: Vec::new(),
    };
    state.set_host(host.clone());
    let len_after_first = state.host_keys().len();
    state.set_host(host);
    assert_eq!(
        state.host_keys().len(),
        len_after_first,
        "re-announcing the same host must not create a duplicate session",
    );
}

// ── FLUX-061 multi-device attribution (ADR-0062) ────────────────────────────

/// Telemetry arriving for a host id the client has no announce for (e.g. the
/// announce frame lagged the first telemetry batch) must still create that
/// connection's session — keyed by the id, not collapsed into the active
/// session — and the identity degrades gracefully until the announce lands.
#[test]
fn tagged_telemetry_for_unknown_id_creates_its_own_session() {
    let state = DevToolsState::new();
    state.handle_telemetry_for(7, step(5));
    let key = state
        .host_keys()
        .into_iter()
        .find(|k| k.id == Some(7))
        .expect("session keyed by the unknown connection id");
    let session = state.session_state(&key).expect("session present");
    assert_eq!(session.timeline_len(), 1);
    assert_eq!(session.vm_state().bytecode_offset, Some(5));
    // Identity is unknown until the announce arrives; the label still
    // disambiguates by id.
    assert_eq!(key.label(), "host #7");
}
