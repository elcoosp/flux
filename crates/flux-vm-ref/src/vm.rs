//! The reference VM interpreter.
//!
//! This is the behavioral oracle for the Flux instruction set (Appendix E). The
//! Swift (FLUX-006) and Kotlin (FLUX-007) runtimes must match its observable
//! outputs on every vector under `/tests/isa-vectors/`. The semantics encoded
//! here incorporate the resolutions in ADR-0021 (HALT is free), ADR-0022
//! (lengths from the width table), ADR-0023 (integer DIV/MOD by zero raises
//! `DivByZero`; float DIV by zero is IEEE `±inf`), and ADR-0024 (`GET_FIELD` on
//! `Null` raises `NullDereference`, other non-records raise `TypeMismatch`).
//!
//! # Module layout (FLUX-088 split of the former 1218-line `vm.rs`)
//!
//! One single-responsibility module per opcode family (mirroring the host-VM
//! family split the issue prescribes), plus the stores, entry points and the
//! shared interpreter tail; this file keeps only the vocabulary re-exports
//! that make the split invisible to every consumer (`pub use vm::{...}` in
//! `lib.rs`, …):
//!
//! - [`state`] — terminal outcomes: [`VmOutcome`], [`RunResult`],
//!   [`SuspendState`], [`CellState`].
//! - [`signals`] — the [`SignalStore`] trait and the [`InMemorySignals`] test
//!   store.
//! - [`capability`] — the `CALL_CAP` registry and the oracle parity stubs
//!   (ADR-0045).
//! - [`memory_pool`] — the per-dispatch allocation pool behind
//!   `MemoryExhausted` (Appendix E §E.6, ADR-0060).
//! - [`exec`] — the public entry points ([`run`], [`run_resumable`],
//!   [`resume`]) and the terminal-outcome assembly.
//! - [`interp`] — the shared fetch-decode-execute tail and the `AWAIT`/
//!   `CALL_CAP` bridge.
//! - [`expect`] — the operand type-narrowing helpers shared by every family.
//! - [`ops_arith`] / [`ops_compare`] / [`ops_string`] / [`ops_memory`] /
//!   [`ops_control`] — the opcode families.

mod capability;
mod exec;
mod expect;
mod interp;
mod memory_pool;
mod ops_arith;
mod ops_compare;
mod ops_control;
mod ops_memory;
mod ops_string;
mod signals;
mod state;

pub use capability::{CapabilityImpl, CapabilityRegistry};
pub use exec::{
    resume, resume_with_registry, run, run_resumable, run_resumable_with_registry,
    run_with_registry,
};
pub use signals::{InMemorySignals, SignalStore};
pub use state::{CellState, RunResult, SuspendState, VmOutcome};
