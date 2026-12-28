//! The shared interpreter tail: the fetch-decode-execute loop every entry
//! point runs (v1 [`crate::vm::run`], v2 [`crate::vm::run_resumable`],
//! [`crate::vm::resume`]). Split out of the former monolithic `vm.rs`
//! (FLUX-088); the loop flow and every inline arm are verbatim, and the
//! opcode families themselves live in the `ops_*` sibling modules.

use flux_syntax::opcode::Opcode;
use flux_syntax::{SignalId, StringTable, Value};

use super::capability::CapabilityRegistry;
use super::memory_pool::AllocationPool;
use super::ops_arith;
use super::ops_compare;
use super::ops_control;
use super::ops_memory;
use super::ops_string;
use super::signals::SignalStore;
use super::state::CellState;
use crate::decode::Instruction;
use crate::error::{VmError, VmErrorKind};

/// The interpreter's ambient environment: the signal graph, the intern table
/// and the capability registry. Grouped into one context so the tail keeps a
/// small parameter list (`regs`/`gas` stay separate — they are the mutable
/// machine state the loop and every opcode family touch directly).
pub(crate) struct InterpCtx<'a, S: SignalStore + ?Sized> {
    /// The signal graph the handler reads and writes (`READ_SIGNAL`,
    /// `WRITE_SIGNAL`, `CALL_CAP`, `AWAIT`).
    pub signals: &'a mut S,
    /// The intern table resolving `StringId` operands (`STR_LEN`,
    /// `STR_CONCAT`).
    pub strings: &'a StringTable,
    /// The capability registry backing `CALL_CAP` (ADR-0045).
    pub registry: &'a CapabilityRegistry,
    /// The per-dispatch allocation pool behind `MemoryExhausted`
    /// (Appendix E §E.6, ADR-0060). Fresh for every entry-point invocation,
    /// mirroring the hosts' per-dispatch budget.
    pub pool: AllocationPool,
}

/// How the shared tail interpreter terminated.
pub(crate) enum ControlFlow {
    /// Reached `HALT`; the caller assembles the final [`super::state::VmOutcome`].
    Halt,
    /// Hit `AWAIT`; `resume_ip` is the byte offset of the next instruction and
    /// `future_reg` is the register holding the awaited future handle.
    Suspend {
        /// Byte offset of the instruction after the suspending `AWAIT`.
        resume_ip: u32,
        /// Register holding the awaited future handle (the result-cell id).
        future_reg: u8,
        /// Register receiving the awaited value on resume.
        result_reg: u8,
    },
}

/// Returns the byte offset of the instruction that follows `instr` in the program.
#[must_use]
pub(crate) fn next_offset(instr: &Instruction) -> u32 {
    instr.offset + u32::from(instr.opcode.instruction_len())
}

/// Executes instructions starting at `start_offset` until `HALT` or `AWAIT`.
///
/// Shared by the resumable entry points (entry from offset 0) and
/// [`crate::vm::resume`] (entry from the captured `resume_ip`). Every opcode
/// except `AWAIT` is evaluated here; `AWAIT` returns
/// [`ControlFlow::Suspend`] with the offset of the following instruction.
///
/// # Errors
///
/// Returns a [`VmError`] on gas exhaustion, bad dispatch, type mismatch,
/// out-of-bounds access, null dereference or division by zero — identical to
/// the pre-split monolith.
pub(crate) fn exec_tail<S: SignalStore>(
    program: &[Instruction],
    offsets: &[u32],
    start_offset: u32,
    regs: &mut [Value; 16],
    gas: &mut u32,
    ctx: &mut InterpCtx<'_, S>,
) -> Result<ControlFlow, VmError> {
    // Audit fix: an unresolvable `start_offset` (crafted SuspendState, or an
    // AWAIT as the final instruction) must surface as `InvalidDispatch`, not
    // silently return `Halt` with partial state.
    let start_index = offsets
        .iter()
        .position(|&o| o == start_offset)
        .ok_or_else(|| VmError::at(VmErrorKind::InvalidDispatch, start_offset))?;
    let mut ip_index = start_index;

    while ip_index < program.len() {
        let instr: &Instruction = &program[ip_index];
        let op = instr.opcode;
        if op == Opcode::Halt {
            return Ok(ControlFlow::Halt);
        }
        if *gas == 0 {
            return Err(VmError::at(VmErrorKind::GasExhausted, instr.offset));
        }
        *gas -= 1;
        // Mirror the live gas budget into r15 (Appendix E §E.3; ADR-0021).
        regs[15] = Value::Int(i64::from(*gas));
        let next_index = ip_index + 1;
        let off = instr.offset;

        match op {
            Opcode::Await => {
                // `result_reg` (u8 operand 0) is where the resolved value lands;
                // `future_reg` (u8 operand 1) holds the result-cell signal id.
                let result_reg = instr.u8(0);
                let future_reg = instr.u8(1);
                let cell_id = match regs[usize::from(future_reg)] {
                    // Audit fix: reject an out-of-range i64 payload instead of
                    // silently truncating to the low 32 bits and awaiting a
                    // *different* cell than the handler meant.
                    Value::Int(n) if n >= 0 && n <= i64::from(u32::MAX) => n as SignalId,
                    _ => return Err(VmError::at(VmErrorKind::TypeMismatch, instr.offset)),
                };
                let st = ctx.signals.cell_state(cell_id);
                match st {
                    CellState::Ready(value) => {
                        regs[usize::from(result_reg)] = value;
                    }
                    CellState::Pending => {
                        return Ok(ControlFlow::Suspend {
                            resume_ip: next_offset(instr),
                            future_reg,
                            result_reg,
                        });
                    }
                    CellState::Error(_) => {
                        return Err(VmError::at(VmErrorKind::TypeMismatch, instr.offset));
                    }
                }
            }
            Opcode::ReadSignal => {
                let dst = instr.u8(0);
                let id = instr.u32(1);
                let value = ctx.signals.read(id).unwrap_or(Value::Null);
                // The read materializes a copy of the signal value (ADR-0060).
                ctx.pool.charge_value(&value, instr.offset)?;
                regs[usize::from(dst)] = value;
            }
            Opcode::WriteSignal => {
                let id = instr.u32(0);
                // The copy written into the graph materializes its deep size
                // (ADR-0060); without the charge a handler could grow the
                // graph without bound across distinct signal ids.
                ctx.pool
                    .charge_value(&regs[usize::from(instr.u8(4))], instr.offset)?;
                let src = regs[usize::from(instr.u8(4))].clone();
                ctx.signals.write(id, src);
            }
            Opcode::CallCap => {
                let result_reg = instr.u8(0);
                let cap_id = instr.u32(1);
                let method_id = instr.u16(5);
                let args_reg = instr.u8(7);
                // Unified sync/async capability bridge (ADR-0045): the impl creates a
                // result cell and returns its signal id; `result_reg` receives that id.
                // An unregistered `(capId, methodId)` is a type error (the VM cannot
                // invent a capability), matching the host contract.
                ctx.pool
                    .charge_value(&regs[usize::from(args_reg)], instr.offset)?;
                let args = regs[usize::from(args_reg)].clone();
                match ctx.registry.lookup(cap_id, method_id) {
                    Some(impl_) => {
                        let id = impl_(cap_id, method_id, &args, ctx.signals);
                        regs[usize::from(result_reg)] = Value::Int(i64::from(id));
                    }
                    None => return Err(VmError::at(VmErrorKind::TypeMismatch, instr.offset)),
                }
            }
            Opcode::Jump | Opcode::CondJump | Opcode::CondJumpNot | Opcode::MatchTag => {
                if let Some(target) =
                    ops_control::jump(op, instr, offsets, next_index, regs, off, &mut ctx.pool)?
                {
                    ip_index = target;
                    continue;
                }
            }
            Opcode::LoadIntConst
            | Opcode::LoadFloatConst
            | Opcode::LoadBoolConst
            | Opcode::LoadStrConst
            | Opcode::LoadNull
            | Opcode::Mov
            | Opcode::Nop => {
                ops_control::loads(op, instr, regs, off, &mut ctx.pool)?;
            }
            Opcode::GasCheck => {
                let budget = instr.u32(0);
                if *gas < budget {
                    return Err(VmError::at(VmErrorKind::GasExhausted, instr.offset));
                }
            }
            Opcode::EqI64 | Opcode::LtI64 | Opcode::GtI64 | Opcode::LteI64 | Opcode::GteI64 => {
                ops_compare::int_compare(op, instr, regs, off, &mut ctx.pool)?;
            }
            Opcode::AddI64 | Opcode::SubI64 | Opcode::MulI64 | Opcode::DivI64 | Opcode::ModI64 => {
                ops_arith::int_arith(op, instr, regs, off, &mut ctx.pool)?;
            }
            Opcode::NegI64 => {
                ops_arith::neg_int(instr, regs, off, &mut ctx.pool)?;
            }
            Opcode::EqF64 | Opcode::LtF64 | Opcode::GtF64 => {
                ops_compare::float_compare(op, instr, regs, off, &mut ctx.pool)?;
            }
            Opcode::AddF64 | Opcode::SubF64 | Opcode::MulF64 | Opcode::DivF64 => {
                ops_arith::float_arith(op, instr, regs, off, &mut ctx.pool)?;
            }
            Opcode::NegF64 => {
                ops_arith::neg_float(instr, regs, off, &mut ctx.pool)?;
            }
            Opcode::I64ToF64 => {
                ops_arith::int_to_float(instr, regs, off, &mut ctx.pool)?;
            }
            Opcode::F64ToI64 => {
                ops_arith::float_to_int(instr, regs, off, &mut ctx.pool)?;
            }
            Opcode::AndBool | Opcode::OrBool | Opcode::NotBool | Opcode::BoolEq => {
                ops_compare::bool_logic(op, instr, regs, off, &mut ctx.pool)?;
            }
            Opcode::IsNull => {
                ops_compare::is_null(instr, regs, off, &mut ctx.pool)?;
            }
            Opcode::StrIntern
            | Opcode::StrEq
            | Opcode::StrLen
            | Opcode::StrConcat
            | Opcode::ToString => {
                ops_string::step(op, instr, regs, off, ctx.strings, &mut ctx.pool)?;
            }
            Opcode::AllocRecord
            | Opcode::GetField
            | Opcode::SetField
            | Opcode::RecordEq
            | Opcode::AllocList
            | Opcode::ListPush
            | Opcode::ListGet
            | Opcode::ListLen
            | Opcode::ListConcat
            | Opcode::ListInsert
            | Opcode::ListRemove
            | Opcode::ListClear
            | Opcode::ListRemoveItem => {
                ops_memory::step(op, instr, regs, off, &mut ctx.pool)?;
            }
            Opcode::ExtractField => {
                let dst = instr.u8(0);
                let idx = instr.u16(1);
                ctx.pool
                    .charge_value(&regs[usize::from(instr.u8(3))], off)?;
                let val = regs[usize::from(instr.u8(3))].clone();
                let field = ops_memory::get_field(val, idx, off, &mut ctx.pool)?;
                regs[usize::from(dst)] = field;
            }
            Opcode::Halt => return Ok(ControlFlow::Halt),
            // `Opcode` is `#[non_exhaustive]`; the decoder only yields known variants.
            _ => return Err(VmError::at(VmErrorKind::InvalidDispatch, instr.offset)),
        }
        ip_index = next_index;
    }
    Ok(ControlFlow::Halt)
}
