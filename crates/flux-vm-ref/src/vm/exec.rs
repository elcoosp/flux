//! The public entry points of the reference VM: the v1 [`run`] family, the
//! resumable v2 [`run_resumable`] family, and [`resume`] (ADR-0044). Split
//! out of the former monolithic `vm.rs` (FLUX-088); the bodies are verbatim.

use flux_syntax::opcode::Opcode;
use flux_syntax::{StringTable, Value};

use super::capability::CapabilityRegistry;
use super::interp::{ControlFlow, InterpCtx, exec_tail};
use super::memory_pool::AllocationPool;
use super::signals::SignalStore;
use super::state::{RunResult, SuspendState, VmOutcome};
use crate::decode::decode_program;
use crate::error::VmError;
use crate::error::VmErrorKind;

/// Handler entry gas budget (Appendix E §E.3; mirrored into r15).
pub(crate) const ENTRY_GAS: u32 = 100_000;

/// Sorts a signal snapshot for deterministic suspension capture.
fn snapshot_sorted(signals: &mut impl SignalStore) -> Vec<(flux_syntax::SignalId, Value)> {
    let mut out = signals.snapshot();
    out.sort_by_key(|(k, _)| *k);
    out
}

/// Runs `bytecode` with resumable semantics, returning either a final [`VmOutcome`]
/// or a [`RunResult::Suspended`] continuation at the first `AWAIT` (ADR-0044).
///
/// This is the v2 entry point for async-capable handlers. The v1 [`run`] is a thin
/// wrapper that asserts the handler never suspends (it always reaches `HALT`), so
/// existing callers and ISA golden vectors are unaffected.
///
/// # Errors
///
/// Returns a [`VmError`] when the handler faults before halting or suspending
/// (gas exhaustion, bad dispatch, type error, out-of-bounds access, null
/// dereference, or division by zero).
pub fn run_resumable(
    bytecode: &[u8],
    signals: &mut impl SignalStore,
    strings: &StringTable,
    payload: Value,
) -> Result<RunResult, VmError> {
    run_resumable_with_registry(
        bytecode,
        signals,
        strings,
        payload,
        &CapabilityRegistry::with_parity_stubs(),
    )
}

/// Audit T-335.2: exposed for conformance tests that need to inject a custom
/// capability registry.
pub fn run_resumable_with_registry(
    bytecode: &[u8],
    signals: &mut impl SignalStore,
    strings: &StringTable,
    payload: Value,
    registry: &CapabilityRegistry,
) -> Result<RunResult, VmError> {
    let program = decode_program(bytecode)?;
    let offsets: Vec<u32> = program.iter().map(|i| i.offset).collect();
    let mut regs = std::array::from_fn(|_| Value::Null);
    regs[0] = payload;
    regs[15] = Value::Int(i64::from(ENTRY_GAS));
    let mut gas: u32 = ENTRY_GAS;

    let mut ctx = InterpCtx {
        signals,
        strings,
        registry,
        pool: AllocationPool::new(),
    };
    match exec_tail(&program, &offsets, 0, &mut regs, &mut gas, &mut ctx)? {
        ControlFlow::Halt => Ok(finish(regs, gas, signals)),
        ControlFlow::Suspend {
            resume_ip,
            future_reg,
            result_reg,
        } => {
            let written = snapshot_sorted(signals);
            Ok(RunResult::Suspended(SuspendState {
                program: bytecode.to_vec(),
                resume_ip,
                registers: regs,
                gas_remaining: gas,
                signals: written,
                future_reg,
                result_reg,
            }))
        }
    }
}

/// Continues a suspended handler (ADR-0044), delivering `value` as the awaited result.
///
/// Re-enters the interpreter at [`SuspendState::resume_ip`] with `value` in `r0` and
/// the captured registers/gas restored. The signal writes captured at suspend time are
/// folded back into `signals` before resuming so subsequent reads observe them.
///
/// # Errors
///
/// Returns a [`VmError`] if the resumed handler faults (same fault classes as
/// [`run_resumable`]).
pub fn resume(
    state: SuspendState,
    signals: &mut impl SignalStore,
    strings: &StringTable,
    value: Value,
) -> Result<RunResult, VmError> {
    resume_with_registry(
        state,
        signals,
        strings,
        value,
        &CapabilityRegistry::with_parity_stubs(),
    )
}

/// Audit T-335.2: exposed for conformance tests that need to inject a custom
/// capability registry.
pub fn resume_with_registry(
    state: SuspendState,
    signals: &mut impl SignalStore,
    strings: &StringTable,
    value: Value,
    registry: &CapabilityRegistry,
) -> Result<RunResult, VmError> {
    // The fresh dispatch's pool exists before the fold so the captured-signal
    // copies it materializes are charged against it (ADR-0060).
    let mut pool = AllocationPool::new();
    for (id, v) in &state.signals {
        pool.charge_value(v, 0)?;
        signals.write(*id, v.clone());
    }
    let program = decode_program(&state.program)?;
    let offsets: Vec<u32> = program.iter().map(|i| i.offset).collect();
    let mut regs = state.registers;
    // `SuspendState` has public fields, so a host-crafted state can name any
    // byte as `result_reg`; writing it unvalidated would panic on the register
    // file instead of surfacing a fault (same class as the `resume_ip` check
    // inside `exec_tail`).
    if usize::from(state.result_reg) >= 16 {
        return Err(VmError::at(VmErrorKind::IndexOutOfBounds, state.resume_ip));
    }
    regs[usize::from(state.result_reg)] = value;
    // A crafted state claiming more remaining gas than a fresh entry could
    // ever hold would later underflow `ENTRY_GAS - gas` in `finish`.
    if state.gas_remaining > ENTRY_GAS {
        return Err(VmError::at(VmErrorKind::GasExhausted, state.resume_ip));
    }
    let mut gas = state.gas_remaining;

    let mut ctx = InterpCtx {
        signals,
        strings,
        registry,
        pool,
    };
    match exec_tail(
        &program,
        &offsets,
        state.resume_ip,
        &mut regs,
        &mut gas,
        &mut ctx,
    )? {
        ControlFlow::Halt => Ok(finish(regs, gas, signals)),
        ControlFlow::Suspend {
            resume_ip,
            future_reg,
            result_reg,
        } => {
            let written = snapshot_sorted(signals);
            Ok(RunResult::Suspended(SuspendState {
                program: state.program,
                resume_ip,
                registers: regs,
                gas_remaining: gas,
                signals: written,
                future_reg,
                result_reg,
            }))
        }
    }
}

/// Assembles the terminal [`VmOutcome`] from the live interpreter state.
fn finish(regs: [Value; 16], gas: u32, signals: &mut impl SignalStore) -> RunResult {
    let out_signals = signals.snapshot();
    RunResult::Halt(VmOutcome {
        signals: out_signals,
        registers: regs,
        // `saturating_sub`: `resume` validates gas up front, but a defense in
        // depth here keeps a future caller from underflowing in debug builds.
        gas_used: ENTRY_GAS.saturating_sub(gas),
    })
}

/// Runs `bytecode` to completion against `signals`, with `payload` in `r0`.
///
/// This is the v1 entry point. v1 handlers never emit `AWAIT` (that opcode is an
/// MLP v2 addition, ADR-0044), so this always reaches `HALT` and returns a
/// [`VmOutcome`]. It delegates to the shared `exec_tail` interpreter used by the
/// resumable [`run_resumable`] / [`resume`] path, so the two execution models stay
/// in lockstep and cannot drift.
///
/// `strings` is the interning table that resolves `StringId` operands for
/// `StrLen` (Appendix E §E.5).
///
/// # Errors
///
/// Returns a [`VmError`] when the handler faults (gas exhaustion, bad dispatch,
/// type error, out-of-bounds access, null dereference, or division by zero).
pub fn run(
    bytecode: &[u8],
    signals: &mut impl SignalStore,
    strings: &StringTable,
    payload: Value,
) -> Result<VmOutcome, VmError> {
    run_with_registry(
        bytecode,
        signals,
        strings,
        payload,
        &CapabilityRegistry::with_parity_stubs(),
    )
}

/// Audit T-335.2: exposed for conformance tests that need to inject a custom
/// capability registry (e.g. real fakes instead of the parity stubs). Existing
/// callers use the public [`run`] which defaults to [`CapabilityRegistry::with_parity_stubs`].
pub fn run_with_registry(
    bytecode: &[u8],
    signals: &mut impl SignalStore,
    strings: &StringTable,
    payload: Value,
    registry: &CapabilityRegistry,
) -> Result<VmOutcome, VmError> {
    let program = decode_program(bytecode)?;
    // v1 bytecode never emits `AWAIT` (an MLP v2 opcode, ADR-0044). If one is present the
    // program is malformed for the v1 entry point: reject it rather than silently running the
    // resumable interpreter, which would otherwise continue past a `Ready` cell. This keeps
    // the v1 contract (no suspension) intact while `run_resumable` handles async handlers.
    if program
        .iter()
        .any(|instr| matches!(instr.opcode, Opcode::Await))
    {
        return Err(VmError::at(VmErrorKind::InvalidDispatch, 0));
    }
    let offsets: Vec<u32> = program.iter().map(|i| i.offset).collect();
    let mut regs = std::array::from_fn(|_| Value::Null);
    regs[0] = payload;
    regs[15] = Value::Int(i64::from(ENTRY_GAS));
    let mut gas: u32 = ENTRY_GAS;

    let mut ctx = InterpCtx {
        signals,
        strings,
        registry,
        pool: AllocationPool::new(),
    };
    match exec_tail(&program, &offsets, 0, &mut regs, &mut gas, &mut ctx)? {
        ControlFlow::Halt => {
            let out_signals = signals.snapshot();
            Ok(VmOutcome {
                signals: out_signals,
                registers: regs,
                gas_used: ENTRY_GAS - gas,
            })
        }
        // v1 bytecode contains no `AWAIT`, so this arm is unreachable for v1 callers.
        ControlFlow::Suspend { .. } => Err(VmError::at(VmErrorKind::InvalidDispatch, 0)),
    }
}
