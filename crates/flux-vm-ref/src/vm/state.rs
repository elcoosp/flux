//! Terminal run outcomes and the async continuation captured at `AWAIT`
//! (ADR-0044, MLP v2 async). Split out of the former monolithic `vm.rs`
//! (FLUX-088); behavior is unchanged and the types are re-exported from the
//! `vm` module root exactly as before.

use flux_syntax::{SignalId, Value};

/// Result of running a handler to completion.
#[derive(Clone, Debug, PartialEq)]
pub struct VmOutcome {
    /// Final values of all signal cells that were written.
    pub signals: Vec<(SignalId, Value)>,
    /// Final values of the 16 registers (r0 = entry payload, r15 = remaining gas).
    pub registers: [Value; 16],
    /// Number of non-`HALT` instructions executed (ADR-0021).
    pub gas_used: u32,
}

/// The captured continuation of a suspended handler (ADR-0044, MLP v2 async).
///
/// The reference VM is a flat register machine with no call stack, so a suspend is
/// exactly its live interpreter state: the next instruction offset, the register
/// file, the remaining gas, and the snapshot of signal cells that had been written
/// before the `AWAIT`. [`crate::vm::resume`] re-enters the interpreter at `resume_ip`
/// with the delivered value placed in `result_reg`.
/// `SuspendState` struct.
///
/// The register file is captured verbatim — the value delivered on `resume`
/// is written to `result_reg`, **not** `r0`.  Callers that inspect
/// `registers[future_reg]` to find the future handle are unaffected.
#[derive(Clone, Debug, PartialEq)]
pub struct SuspendState {
    /// The original bytecode program, re-decoded on resume so the tail can be
    /// executed from `resume_ip` without the caller retaining the bytes.
    pub program: Vec<u8>,
    /// Byte offset of the instruction to execute on resume (the byte after `AWAIT`).
    pub resume_ip: u32,
    /// Register file at the point of suspension.
    pub registers: [Value; 16],
    /// Remaining gas at the point of suspension; continues decrementing on resume.
    pub gas_remaining: u32,
    /// Signal cells written before the suspend, replayed into the graph on resume.
    pub signals: Vec<(SignalId, Value)>,
    /// The register holding the awaited future handle at the point of suspension.
    /// The executor reads `registers[future_reg]` to obtain the future it must
    /// resolve, then resumes with the resolved value written to
    /// `registers[result_reg]`.
    pub future_reg: u8,
    /// The register that receives the awaited value on resume (the `result_reg`
    /// field of the suspending `AWAIT` instruction). The compiler currently
    /// always emits 0, so this preserves existing behavior while allowing
    /// non-zero result registers for future correctness.
    pub result_reg: u8,
}

/// The outcome of a (possibly resumable) handler run.
///
/// `Halt` is the v1 terminal result and is byte-for-byte what [`crate::vm::run`]
/// returns. `Suspended` is new for v2: the handler hit `AWAIT` and must be
/// continued via [`crate::vm::resume`]. This enum is additive — existing v1
/// callers that use [`crate::vm::run`] never observe `Suspended`.
#[derive(Clone, Debug, PartialEq)]
pub enum RunResult {
    /// The handler reached `HALT` and produced a final outcome.
    Halt(VmOutcome),
    /// The handler suspended on `AWAIT`; continue it with [`crate::vm::resume`].
    Suspended(SuspendState),
}

/// Reactive state of a signal cell (ADR-0045, MLP v2 async capability bridge).
///
/// A capability call creates a result cell. A *synchronous* method writes
/// `Ready(value)` before returning; an *asynchronous* method leaves the cell
/// `Pending` and the host resolves it later (writing `Ready` or `Error`). `AWAIT`
/// parks while the cell is `Pending` and consumes the value once `Ready`.
#[derive(Clone, Debug, PartialEq)]
pub enum CellState {
    /// The cell has settled with `value`.
    Ready(Value),
    /// The cell is waiting on an in-flight async capability.
    Pending,
    /// The capability faulted; `value` is the error payload.
    Error(Value),
}
