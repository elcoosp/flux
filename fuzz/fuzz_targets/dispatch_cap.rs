//! `cargo fuzz` target for the capability dispatch path (roadmap §2.0.6,
//! "Fuzz the capability dispatch path the same way LANE-D fuzzed the wire").
//!
//! Threat model (roadmap §2.0.6 + ADR-0057): a compromised dev server can push
//! arbitrary handler bytecode — and arbitrary payload/cell-resolution values —
//! into the host VM. The contract the harness enforces: attacker-controlled
//! input NEVER panics; every `CALL_CAP` either dispatches a registered
//! capability through the real ADR-0044/0045 bridge (sync settle before
//! return / async suspend, then host resume) or faults with a typed
//! [`flux_vm_ref::VmError`]. The seam is the REAL oracle entry points:
//! `decode_program` (inside `run_resumable_with_registry`) →
//! `run_resumable_with_registry` → `resume_with_registry`, against the
//! production parity-stub registry — the same `CapabilityRegistry` shape the
//! hosts mirror (`Registry.swift` / `CapabilityRegistry.kt`).
//!
//! libFuzzer aborts the process on ANY panic, so a green run means the
//! dispatch is total on attacker input. The deterministic twins of these
//! assertions live in `crates/flux-vm-ref/tests/capability_dispatch_gate.rs`.

#![no_main]

use flux_syntax::{StringTable, Value};
use flux_vm_ref::{
    CapabilityRegistry, InMemorySignals, RunResult, resume_with_registry,
    run_resumable_with_registry,
};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let registry = CapabilityRegistry::with_parity_stubs();
    let strings = StringTable::new();
    let mut signals = InMemorySignals::default();
    let run = run_resumable_with_registry(
        data,
        &mut signals,
        &strings,
        attacker_payload(data),
        &registry,
    );
    let Ok(RunResult::Suspended(state)) = run else {
        // Decode fault or dispatch fault: the typed-error path. The assert-free
        // return is the point — a fault is a `VmError`, never a panic.
        return;
    };
    // A pending capability cell was parked; the host completes it. The
    // resolution value is also attacker-influenced under the threat model
    // (a compromised server controls what the host delivers).
    let resolved = Value::Int(i64::from(state.resume_ip));
    let _ = resume_with_registry(state, &mut signals, &strings, resolved, &registry);
});

/// Derives a handler payload from attacker bytes so the dispatch impls see
/// non-`Null` argument shapes: the sync parity stub echoes `Record` field 0
/// (golden `call_cap_basic`), so the harness must reach it with records, bare
/// scalars, lists and nulls.
fn attacker_payload(data: &[u8]) -> Value {
    let Some(&last) = data.last() else {
        return Value::Null;
    };
    let len = i64::from(u32::try_from(data.len()).unwrap_or(u32::MAX));
    match last % 4 {
        0 => Value::Null,
        1 => Value::Int(padded_i64(data)),
        2 => Value::Record(vec![
            (0, Value::Int(len)),
            (1, Value::Bool(last & 1 == 1)),
        ]),
        _ => Value::List(vec![Value::Int(len), Value::Null]),
    }
}

/// Little-endian `i64` from the first 8 input bytes, zero-padded when the
/// input is shorter (total on every input length).
fn padded_i64(data: &[u8]) -> i64 {
    let mut buf = [0u8; 8];
    let n = data.len().min(8);
    buf[..n].copy_from_slice(&data[..n]);
    i64::from_le_bytes(buf)
}
