//! Roadmap gate (docs/roadmaps/flux-roadmap-to-1.0.md §2.0.6, "Security pass
//! on the capability system"): "**Fuzz the capability dispatch path the same
//! way LANE-D fuzzed the wire (`flux-ir-serde`).**"
//!
//! Two layers:
//!
//! 1. The file-level gate — the `dispatch_cap` cargo-fuzz target exists, is
//!    registered in `fuzz/Cargo.toml`, is built and run by
//!    `.github/workflows/wire-fuzz.yml`, and has a curated seed corpus emitted
//!    by the `gen_corpus` example (the same fail-closed conventions FLUX-085
//!    pinned for the wire decoders). Deleting any of those pieces turns this
//!    suite red again.
//! 2. Deterministic contract pins for the dispatch itself — the properties the
//!    fuzz target asserts, made executable without libFuzzer:
//!    - an unregistered `(capId, methodId)` faults with a typed
//!      [`VmErrorKind::TypeMismatch`] ("denied grant returns a Capability
//!      error, never a crash" — roadmap §3, capabilities.flux contract);
//!    - the registered synchronous stub settles its result cell before
//!      returning and the `CALL_CAP` destination register receives the cell id;
//!    - the registered asynchronous stub suspends and the dispatch completes
//!      on `resume_with_registry` (ADR-0044/0045 bridge);
//!    - the dispatch is total over attacker-chosen operands: every register
//!      index and the cap/method boundary values return `Ok` or a typed
//!      `VmError`, never a panic.
//!    - attacker bytecode cannot exhaust memory inside the gas budget: the
//!      harness's first find (`LIST_PUSH r0, r0` doubling a list per
//!      instruction — a 125-byte program reached 2.3 GB RSS before ADR-0060)
//!      now faults with `MemoryExhausted`, per Appendix E §E.6's "16 MB pool".

use std::path::PathBuf;

use flux_syntax::opcode::raw;
use flux_syntax::{StringTable, Value};
use flux_vm_ref::{
    CapabilityRegistry, InMemorySignals, RunResult, SignalStore, VmErrorKind, resume_with_registry,
    run_resumable_with_registry,
};

/// The final-signal lookup over `VmOutcome::signals` (a sorted `(SignalId,
/// Value)` list, Appendix E golden-vector shape).
fn final_signal(outcome_signals: &[(u32, Value)], id: u32) -> Option<Value> {
    outcome_signals
        .iter()
        .find(|(sid, _)| *sid == id)
        .map(|(_, v)| v.clone())
}

fn repo_root() -> PathBuf {
    let mut p = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    p.push("..");
    p.push("..");
    p
}

fn fuzz_dir() -> PathBuf {
    let mut p = repo_root();
    p.push("fuzz");
    p
}

/// `CALL_CAP` (0x90): opcode, result_reg(u8), cap_id(u32), method_id(u16),
/// args_reg(u8) — 8 payload bytes per Appendix E §E.1.
fn call_cap(result_reg: u8, cap_id: u32, method_id: u16, args_reg: u8) -> Vec<u8> {
    let mut b = vec![raw::CALL_CAP, result_reg];
    b.extend_from_slice(&cap_id.to_le_bytes());
    b.extend_from_slice(&method_id.to_le_bytes());
    b.push(args_reg);
    b
}

/// `CALL_CAP r1, cap=1, method=1, args=r0` (the registered sync parity stub);
/// `WRITE_SIGNAL s2, r1`; `HALT` — the minimal sync-dispatch program shape.
fn sync_program(result_reg: u8, cap_id: u32, method_id: u16, args_reg: u8) -> Vec<u8> {
    let mut prog = call_cap(result_reg, cap_id, method_id, args_reg);
    // WRITE_SIGNAL sig_id(u32)=2, src_reg(u8)=result_reg
    prog.push(raw::WRITE_SIGNAL);
    prog.extend_from_slice(&2u32.to_le_bytes());
    prog.push(result_reg);
    prog.push(raw::HALT);
    prog
}

// ---------------------------------------------------------------------------
// Layer 1 — the fuzz harness exists and is wired (fails while the §2.0.6
// deliverable is missing).
// ---------------------------------------------------------------------------

/// §2.0.6: the capability dispatch is fuzzed like the wire — a `dispatch_cap`
/// cargo-fuzz target registered in the standalone fuzz crate.
#[test]
fn dispatch_cap_fuzz_target_is_registered() {
    let target = fuzz_dir().join("fuzz_targets").join("dispatch_cap.rs");
    assert!(
        target.is_file(),
        "roadmap §2.0.6 gate: fuzz/fuzz_targets/dispatch_cap.rs is missing — \
         the capability dispatch path has no fuzz target"
    );
    let manifest = std::fs::read_to_string(fuzz_dir().join("Cargo.toml"))
        .expect("fuzz/Cargo.toml must be readable");
    assert!(
        manifest.contains("flux-vm-ref"),
        "fuzz/Cargo.toml must depend on flux-vm-ref (the dispatch seam) for dispatch_cap"
    );
    assert!(
        manifest.contains("name = \"dispatch_cap\""),
        "fuzz/Cargo.toml must register the dispatch_cap [[bin]] target"
    );
}

/// §2.0.6: CI runs the harness — `wire-fuzz.yml` builds and executes
/// `dispatch_cap`, or the fuzzing exists only on paper.
#[test]
fn wire_fuzz_ci_builds_and_runs_dispatch_cap() {
    let workflow = std::fs::read_to_string(
        repo_root()
            .join(".github")
            .join("workflows")
            .join("wire-fuzz.yml"),
    )
    .expect(".github/workflows/wire-fuzz.yml must be readable");
    assert!(
        workflow.contains("fuzz build -O dispatch_cap"),
        "wire-fuzz.yml must build the dispatch_cap target"
    );
    assert!(
        workflow.contains("fuzz run -O dispatch_cap"),
        "wire-fuzz.yml must run the dispatch_cap target"
    );
}

/// §2.0.6 + FLUX-085 conventions: the harness starts from curated real
/// programs emitted by `gen_corpus` (never drifting from the production
/// opcode encoding), not only from random bytes.
#[test]
fn dispatch_cap_seed_corpus_is_curated() {
    let generator = fuzz_dir()
        .join("examples")
        .join("gen_corpus")
        .join("capability.rs");
    assert!(
        generator.is_file(),
        "gen_corpus must have a capability.rs seed family for dispatch_cap"
    );
    let corpus = fuzz_dir().join("corpus").join("dispatch_cap");
    let curated = std::fs::read_dir(&corpus)
        .expect("fuzz/corpus/dispatch_cap must exist")
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().starts_with("real_"))
        .count();
    assert!(
        curated > 0,
        "fuzz/corpus/dispatch_cap has no real_* seeds; run the gen_corpus example and commit them"
    );
}

// ---------------------------------------------------------------------------
// Layer 2 — the dispatch contracts the harness asserts, pinned without
// libFuzzer.
// ---------------------------------------------------------------------------

/// The authorization boundary at the oracle: an unregistered
/// `(capId, methodId)` is a typed `TypeMismatch` fault at the instruction
/// offset — the "denied grant returns a Capability error, never a crash"
/// contract (roadmap §3, `capabilities.flux`), pinned for attacker-chosen ids.
#[test]
fn unregistered_capability_faults_with_type_mismatch() {
    let prog = sync_program(1, 0xDEAD_BE42, 0xBEEF, 0);
    let err = run_resumable_with_registry(
        &prog,
        &mut InMemorySignals::default(),
        &StringTable::new(),
        Value::Null,
        &CapabilityRegistry::with_parity_stubs(),
    )
    .expect_err("unregistered capability must fault");
    assert_eq!(err.kind, VmErrorKind::TypeMismatch);
    assert_eq!(
        err.offset, 0,
        "fault carries the CALL_CAP instruction offset"
    );
}

/// The registered sync stub (`Camera.take`, cap 1/1) settles its result cell
/// before returning: the destination register receives the cell id (99), the
/// cell reads `Ready` with the echoed `arg[0]` (the stub's pinned
/// `call_cap_basic` contract), and the program halts.
#[test]
fn sync_capability_settles_cell_and_returns_cell_id() {
    let prog = sync_program(1, 1, 1, 0);
    let mut signals = InMemorySignals::default();
    // The stub echoes the first field of a Record argument (golden
    // `call_cap_basic`); the payload rides in r0.
    let payload = Value::Record(vec![(0, Value::Int(7))]);
    let out = run_resumable_with_registry(
        &prog,
        &mut signals,
        &StringTable::new(),
        payload,
        &CapabilityRegistry::with_parity_stubs(),
    )
    .expect("registered sync capability must dispatch");
    let RunResult::Halt(outcome) = out else {
        panic!("sync dispatch must not suspend, got {out:?}");
    };
    assert_eq!(outcome.registers[1], Value::Int(99), "r1 = result-cell id");
    assert_eq!(
        final_signal(&outcome.signals, 2),
        Some(Value::Int(99)),
        "WRITE_SIGNAL forwarded the cell id"
    );
    assert_eq!(
        signals.read(99),
        Some(Value::Int(7)),
        "the stub echoed the payload into cell 99 before returning"
    );
}

/// The registered async stub (cap 2/99) leaves its cell `Pending`: the program
/// suspends, and `resume_with_registry` delivers the resolved value into the
/// `AWAIT` destination register — the ADR-0044/0045 dispatch lifecycle.
#[test]
fn async_capability_suspends_then_resume_completes_dispatch() {
    let mut prog = call_cap(1, 2, 99, 0);
    // AWAIT r2, r1 — parks on the Pending cell.
    prog.push(raw::AWAIT);
    prog.push(2);
    prog.push(1);
    // WRITE_SIGNAL s3, r2; HALT.
    prog.push(raw::WRITE_SIGNAL);
    prog.extend_from_slice(&3u32.to_le_bytes());
    prog.push(2);
    prog.push(raw::HALT);

    let registry = CapabilityRegistry::with_parity_stubs();
    let mut signals = InMemorySignals::default();
    let suspended = run_resumable_with_registry(
        &prog,
        &mut signals,
        &StringTable::new(),
        Value::Null,
        &registry,
    )
    .expect("async dispatch must not fault");
    let RunResult::Suspended(state) = suspended else {
        panic!("async capability must suspend, got {suspended:?}");
    };

    let resumed = resume_with_registry(
        state,
        &mut signals,
        &StringTable::new(),
        Value::Str(1),
        &registry,
    )
    .expect("resume on a resolved cell must complete");
    let RunResult::Halt(outcome) = resumed else {
        panic!("completed resume must halt, got {resumed:?}");
    };
    assert_eq!(
        outcome.registers[2],
        Value::Str(1),
        "AWAIT deposited the resolved value into its result register"
    );
}

/// Totality over attacker-chosen operands (the deterministic twin of the fuzz
/// charter): every register index for both `CALL_CAP` register operands, plus
/// the cap/method boundary values, return `Ok` or a typed `VmError` — never a
/// panic, and never a silent success for an undeclared capability.
#[test]
fn capability_dispatch_is_total_over_attacker_operands() {
    let registry = CapabilityRegistry::with_parity_stubs();
    let strings = StringTable::new();

    // Every result_reg × representative args_reg (in-window, boundary, past-window).
    for result_reg in 0..=u8::MAX {
        for args_reg in [0u8, 1, 15, 16, u8::MAX] {
            let prog = sync_program(result_reg, 1, 1, args_reg);
            let result = run_resumable_with_registry(
                &prog,
                &mut InMemorySignals::default(),
                &strings,
                Value::Null,
                &registry,
            );
            assert!(
                result.is_ok() || result.is_err(),
                "dispatch must be total for result_reg={result_reg}, args_reg={args_reg}"
            );
        }
    }

    // Every args_reg × representative result_reg.
    for args_reg in 0..=u8::MAX {
        for result_reg in [0u8, 1, 15, 16, u8::MAX] {
            let prog = sync_program(result_reg, 1, 1, args_reg);
            let result = run_resumable_with_registry(
                &prog,
                &mut InMemorySignals::default(),
                &strings,
                Value::Null,
                &registry,
            );
            assert!(
                result.is_ok() || result.is_err(),
                "dispatch must be total for args_reg={args_reg}, result_reg={result_reg}"
            );
        }
    }

    // cap/method boundaries: only the two registered pairs dispatch; every
    // other combination faults with `TypeMismatch` (the undeclared-grant
    // boundary of the threat model, ADR-0057 §0.6).
    for cap_id in [0u32, 1, 2, 13, 14, 15, 255, 1 << 31, u32::MAX] {
        for method_id in [0u16, 1, 99, 255, u16::MAX] {
            let prog = sync_program(1, cap_id, method_id, 0);
            let result = run_resumable_with_registry(
                &prog,
                &mut InMemorySignals::default(),
                &strings,
                Value::Null,
                &registry,
            );
            let dispatched = matches!((cap_id, method_id), (1, 1) | (2, 99));
            assert_eq!(
                result.is_ok(),
                dispatched,
                "cap {cap_id}/method {method_id} must {} (registered contract)",
                if dispatched { "dispatch" } else { "fault" }
            );
        }
    }
}

// ---------------------------------------------------------------------------
// The allocation pool (Appendix E §E.6 `MemoryExhausted`, ADR-0060) — the
// fuzz harness's first find, pinned deterministically.
// ---------------------------------------------------------------------------

/// `ALLOC_LIST r0, 0` — an empty, growing list register.
fn empty_list(dst: u8) -> Vec<u8> {
    vec![raw::ALLOC_LIST, dst, 0, 0]
}

/// `LIST_PUSH list, src`.
fn list_push(list: u8, src: u8) -> Vec<u8> {
    vec![raw::LIST_PUSH, list, src]
}

/// The fuzzer's OOM artifact shape: `LIST_PUSH r0, r0` doubles the list's
/// deep size on every instruction. Inside the 100k gas budget this reached
/// gigabytes of RSS before ADR-0060; now the pool faults it with
/// `MemoryExhausted` long before gas runs out.
#[test]
fn self_push_doubling_faults_memory_exhausted_not_oom() {
    let mut prog = empty_list(0);
    for _ in 0..64 {
        prog.extend_from_slice(&list_push(0, 0));
    }
    prog.push(raw::HALT);

    let err = run_resumable_with_registry(
        &prog,
        &mut InMemorySignals::default(),
        &StringTable::new(),
        Value::Null,
        &CapabilityRegistry::with_parity_stubs(),
    )
    .expect_err("doubling pushes must cross the 16 MB pool");
    assert_eq!(err.kind, VmErrorKind::MemoryExhausted);
}

/// The Kotlin host's G2 shape (`RuntimeFixesTest.allocation past 16 MiB`):
/// 40 `ALLOC_LIST r0, 65535` reservations each charge 65535 × 8 bytes; the
/// 31st crosses the pool. The oracle must match the host's accounting.
#[test]
fn alloc_list_flood_faults_memory_exhausted() {
    let mut prog = Vec::new();
    for _ in 0..40 {
        prog.extend_from_slice(&[raw::ALLOC_LIST, 0, 0xFF, 0xFF]);
    }
    prog.push(raw::HALT);

    let err = run_resumable_with_registry(
        &prog,
        &mut InMemorySignals::default(),
        &StringTable::new(),
        Value::Null,
        &CapabilityRegistry::with_parity_stubs(),
    )
    .expect_err("over-cap reservations must fault");
    assert_eq!(err.kind, VmErrorKind::MemoryExhausted);
}

/// A program whose reservations stay under the pool runs to completion — and
/// a second dispatch starts from an empty pool (fresh per invocation, the
/// hosts' semantics), so repeating it does not accumulate.
#[test]
fn pool_is_fresh_per_dispatch() {
    // 30 × 65535 × 8 = 15,728,400 bytes — under the 16,000,000 ceiling.
    let mut prog = Vec::new();
    for _ in 0..30 {
        prog.extend_from_slice(&[raw::ALLOC_LIST, 0, 0xFF, 0xFF]);
    }
    prog.push(raw::HALT);
    let registry = CapabilityRegistry::with_parity_stubs();

    for dispatch in 1..=2 {
        let out = run_resumable_with_registry(
            &prog,
            &mut InMemorySignals::default(),
            &StringTable::new(),
            Value::Null,
            &registry,
        )
        .unwrap_or_else(|e| panic!("dispatch {dispatch} must stay under the pool: {e:?}"));
        assert!(
            matches!(out, RunResult::Halt(_)),
            "dispatch {dispatch} must halt"
        );
    }
}

/// `STR_CONCAT` of two large table-resolved strings materializes their join
/// into the table — the string twin of the container-doubling hole; the pool
/// charges the join's bytes before `format!` allocates it.
#[test]
fn str_concat_of_large_strings_faults_memory_exhausted() {
    // Two 8 MiB strings: the resolved copies (8+8 MiB) plus the join (16 MiB)
    // sum to 32 MiB — past the 16 MB pool at the first concat.
    let big = "a".repeat(8_000_000);
    let mut strings = StringTable::new();
    let id = strings.intern(&big);
    let mut prog = vec![raw::LOAD_STR_CONST, 0];
    prog.extend_from_slice(&id.to_le_bytes());
    prog.push(raw::LOAD_STR_CONST);
    prog.push(1);
    prog.extend_from_slice(&id.to_le_bytes());
    prog.extend_from_slice(&[raw::STR_CONCAT, 2, 0, 1]);
    prog.push(raw::HALT);

    let err = run_resumable_with_registry(
        &prog,
        &mut InMemorySignals::default(),
        &strings,
        Value::Null,
        &CapabilityRegistry::with_parity_stubs(),
    )
    .expect_err("over-pool string join must fault");
    assert_eq!(err.kind, VmErrorKind::MemoryExhausted);
}
