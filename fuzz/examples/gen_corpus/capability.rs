//! Capability-dispatch seed family (roadmap §2.0.6): real Appendix E programs
//! assembled with the production raw-opcode encoding so the `dispatch_cap`
//! harness starts from the exact bytecode shapes the VM dispatches — the
//! registered sync stub, the async suspend/resume bridge, the
//! undeclared-capability fault boundary, and register/operand extremes.
//!
//! The programs mirror the deterministic contract pins in
//! `crates/flux-vm-ref/tests/capability_dispatch_gate.rs`; the corpus never
//! drifts because `emit` skips seeds that already exist (same contract as the
//! wire families).

use std::path::Path;

/// `CALL_CAP` (0x90): opcode, result_reg(u8), cap_id(u32), method_id(u16),
/// args_reg(u8) — 8 payload bytes per Appendix E §E.1.
fn call_cap(result_reg: u8, cap_id: u32, method_id: u16, args_reg: u8) -> Vec<u8> {
    let mut b = vec![flux_syntax::opcode::raw::CALL_CAP, result_reg];
    b.extend_from_slice(&cap_id.to_le_bytes());
    b.extend_from_slice(&method_id.to_le_bytes());
    b.push(args_reg);
    b
}

/// Emits the capability-dispatch seeds into `corpus/dispatch_cap`.
pub fn emit(dir: &Path) {
    std::fs::create_dir_all(dir).expect("create dispatch_cap corpus dir");

    // ── Registered sync capability: CALL_CAP r1, cap=1, method=1, args=r0;
    //    WRITE_SIGNAL s2, r1; HALT — the golden `call_cap_basic` shape.
    let mut sync = call_cap(1, 1, 1, 0);
    sync.push(flux_syntax::opcode::raw::WRITE_SIGNAL);
    sync.extend_from_slice(&2u32.to_le_bytes());
    sync.push(1);
    sync.push(flux_syntax::opcode::raw::HALT);
    super::emit(dir, "call_cap_sync_parity", &sync);

    // ── Registered async capability: CALL_CAP r1, cap=2, method=99, args=r0;
    //    AWAIT r2, r1; WRITE_SIGNAL s3, r2; HALT — parks on the Pending cell
    //    and drives the suspend → resume bridge.
    let mut async_prog = call_cap(1, 2, 99, 0);
    async_prog.push(flux_syntax::opcode::raw::AWAIT);
    async_prog.push(2);
    async_prog.push(1);
    async_prog.push(flux_syntax::opcode::raw::WRITE_SIGNAL);
    async_prog.extend_from_slice(&3u32.to_le_bytes());
    async_prog.push(2);
    async_prog.push(flux_syntax::opcode::raw::HALT);
    super::emit(dir, "call_cap_async_suspend", &async_prog);

    // ── Undeclared capability: cap/method far outside the registry — the
    //    typed `TypeMismatch` fault boundary (denied grant, never a crash).
    let undeclared = call_cap(1, 0xDEAD_BE42, 0xBEEF, 0);
    super::emit(dir, "call_cap_undeclared_faults", &undeclared);

    // ── Operand extremes: cap_id = u32::MAX, method_id = u16::MAX, both
    //    register operands at the top of the register file (r15).
    let extremes = call_cap(15, u32::MAX, u16::MAX, 15);
    super::emit(dir, "call_cap_operand_extremes", &extremes);
}
