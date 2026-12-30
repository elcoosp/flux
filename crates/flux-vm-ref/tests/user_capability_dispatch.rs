//! FLUX-046: the oracle dispatches user capabilities registered under the
//! shared derivation.
//!
//! Pins the "server + both hosts agree" contract at the oracle level: a
//! user-declared capability (a name outside the frozen `CAPABILITY_IDL`
//! manifest) lowers to `derive_capability_id(name)` / `derive_method_id(name)`
//! (the reserved `[USER_CAP_BASE, USER_CAP_BASE + 0x1000)` band), and a host
//! that registers its module under exactly those derived ids receives the
//! dispatch — same bytes the compiler emits, same bytes the Kotlin/Swift
//! derivations produce (their tests pin the same fixture vectors).

use flux_syntax::opcode::raw;
use flux_syntax::{StringTable, Value};
use flux_types::capabilities::{USER_CAP_BASE, derive_capability_id, derive_method_id};
use flux_vm_ref::{
    CapabilityRegistry, InMemorySignals, RunResult, SignalStore, VmErrorKind,
    run_resumable_with_registry,
};

/// `CALL_CAP r1, <cap>, <method>, args=r0` + `WRITE_SIGNAL s2, r1` + `HALT`.
fn program(cap_id: u32, method_id: u16) -> Vec<u8> {
    let mut prog = vec![raw::CALL_CAP, 1u8];
    prog.extend_from_slice(&cap_id.to_le_bytes());
    prog.extend_from_slice(&method_id.to_le_bytes());
    prog.push(0u8);
    prog.push(raw::WRITE_SIGNAL);
    prog.extend_from_slice(&2u32.to_le_bytes());
    prog.push(1u8);
    prog.push(raw::HALT);
    prog
}

/// The reference wrapper's sync stub: echoes the first record field into the
/// result cell (the same shape the native `NotesModule.add` settles).
fn echo_first_field(
    _cap_id: u32,
    _method_id: u16,
    args: &Value,
    signals: &mut dyn SignalStore,
) -> u32 {
    let arg = match args {
        Value::Record(fields) if !fields.is_empty() => fields[0].1.clone(),
        _ => Value::Null,
    };
    signals.write(99, arg);
    99
}

/// A user capability registered under the derived id dispatches to its impl:
/// the result cell settles with the wrapper's value and the destination
/// register receives the cell id — the exact flow the native hosts run for a
/// user module.
#[test]
fn user_capability_registered_under_derived_id_dispatches() {
    let cap_id = derive_capability_id("Notes");
    let method_id = derive_method_id("add");
    assert!(
        cap_id >= USER_CAP_BASE,
        "user ids land in the reserved band"
    );

    let mut registry = CapabilityRegistry::new();
    registry.register(cap_id, method_id, echo_first_field);

    let prog = program(cap_id, method_id);
    let payload = Value::Record(vec![(0, Value::Int(7))]);
    let mut signals = InMemorySignals::default();
    let out =
        run_resumable_with_registry(&prog, &mut signals, &StringTable::new(), payload, &registry)
            .expect("registered user capability must dispatch");
    let RunResult::Halt(outcome) = out else {
        panic!("sync user capability must not suspend, got {out:?}");
    };
    assert_eq!(outcome.registers[1], Value::Int(99), "r1 = result-cell id");
    assert_eq!(
        outcome
            .signals
            .iter()
            .find(|(sid, _)| *sid == 2)
            .map(|(_, v)| v.clone()),
        Some(Value::Int(99)),
        "WRITE_SIGNAL forwarded the cell id"
    );
    assert_eq!(
        signals.read(99),
        Some(Value::Int(7)),
        "the stub echoed the payload into cell 99 before returning"
    );
}

/// The derivation is deterministic: the same name always produces the same id
/// (the property the Kotlin/Swift ports must reproduce byte-for-byte).
#[test]
fn derivation_is_stable_across_calls() {
    assert_eq!(derive_capability_id("Notes"), derive_capability_id("Notes"));
    assert_eq!(derive_method_id("add"), derive_method_id("add"));
    // Fixture vectors pinned here AND in the native-host tests
    // (UserCapabilityIdsTest.kt / UserCapabilityIdsTests.swift): if one layer
    // drifts, all three fail together.
    assert_eq!(derive_capability_id("Notes"), 0x1B6A);
    assert_eq!(derive_method_id("add"), 0x1274);
}

/// A user-band id the host never registered still faults with the typed
/// `TypeMismatch` — registering by derivation is mandatory, the band alone
/// admits nothing (fail-closed, mirrors the hosts' registry lookup).
#[test]
fn unregistered_user_band_id_faults() {
    let cap_id = derive_capability_id("NeverRegistered");
    let prog = program(cap_id, derive_method_id("noop"));
    let err = run_resumable_with_registry(
        &prog,
        &mut InMemorySignals::default(),
        &StringTable::new(),
        Value::Null,
        &CapabilityRegistry::new(),
    )
    .expect_err("unregistered user capability must fault");
    assert_eq!(err.kind, VmErrorKind::TypeMismatch);
}
