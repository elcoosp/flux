//! Unit tests for the handler bytecode compiler. Every test compiles through
//! the public entry points and executes the emitted bytecode on the real
//! `flux-vm-ref` VM, so the split modules stay honest end to end.

mod capability_async;
mod control_flow;
mod helpers;
mod registers;
mod thunks;
mod typed_ops;
