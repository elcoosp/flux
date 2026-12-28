//! Control-flow and constant-load opcode families: `JUMP`/`COND_JUMP`/
//! `COND_JUMP_NOT`/`MATCH_TAG` (relative jumps, Appendix E §E.4), the
//! `LOAD_*_CONST` family, `MOV` and `NOP`. Split out of the former monolithic
//! `exec_tail` dispatch (FLUX-088); every arm body is verbatim.

use flux_syntax::Value;
use flux_syntax::opcode::Opcode;

use super::expect::truthy;
use super::memory_pool::{AllocationPool, WORD_BYTES};
use crate::decode::Instruction;
use crate::error::{VmError, VmErrorKind};

/// `JUMP`/`COND_JUMP`/`COND_JUMP_NOT`/`MATCH_TAG`.
///
/// Returns `Ok(Some(target_index))` when the instruction transferred control
/// (the caller must `continue` with that index) and `Ok(None)` when the
/// condition was not taken (fall through to the next instruction).
pub(crate) fn jump(
    op: Opcode,
    instr: &Instruction,
    offsets: &[u32],
    next_index: usize,
    regs: &[Value; 16],
    off: u32,
    pool: &mut AllocationPool,
) -> Result<Option<usize>, VmError> {
    match op {
        Opcode::Jump => Ok(Some(jump_target(instr, next_index, offsets, instr.i32(0))?)),
        Opcode::CondJump | Opcode::CondJumpNot => {
            let taken = truthy(&regs[usize::from(instr.u8(0))], off)?;
            let want = op == Opcode::CondJump;
            if taken == want {
                return Ok(Some(jump_target(instr, next_index, offsets, instr.i32(1))?));
            }
            Ok(None)
        }
        Opcode::MatchTag => {
            // The scrutinee clone materializes its deep size (ADR-0060).
            pool.charge_value(&regs[usize::from(instr.u8(0))], off)?;
            let val = regs[usize::from(instr.u8(0))].clone();
            let tag = instr.u32(1);
            let mut matched = false;
            if let Value::Record(fields) = &val {
                if let Some((_, Value::Int(t))) = fields.first() {
                    matched = *t == i64::from(tag);
                }
            }
            if matched {
                return Ok(Some(jump_target(instr, next_index, offsets, instr.i32(5))?));
            }
            Ok(None)
        }
        _ => unreachable!(),
    }
}

/// `LOAD_INT_CONST`/`LOAD_FLOAT_CONST`/`LOAD_BOOL_CONST`/`LOAD_STR_CONST`/
/// `LOAD_NULL`/`MOV`/`NOP`.
///
/// Every materialization charges the pool (ADR-0060): the `LOAD_*` family
/// writes a fresh scalar (one word), `MOV` clones the source's deep size.
pub(crate) fn loads(
    op: Opcode,
    instr: &Instruction,
    regs: &mut [Value; 16],
    off: u32,
    pool: &mut AllocationPool,
) -> Result<(), VmError> {
    match op {
        Opcode::LoadIntConst => {
            pool.charge(WORD_BYTES, off)?;
            regs[usize::from(instr.u8(0))] = Value::Int(instr.i64(1));
        }
        Opcode::LoadFloatConst => {
            pool.charge(WORD_BYTES, off)?;
            regs[usize::from(instr.u8(0))] = Value::Float(instr.f64(1));
        }
        Opcode::LoadBoolConst => {
            pool.charge(WORD_BYTES, off)?;
            regs[usize::from(instr.u8(0))] = Value::Bool(instr.u8(1) != 0);
        }
        Opcode::LoadStrConst => {
            pool.charge(WORD_BYTES, off)?;
            regs[usize::from(instr.u8(0))] = Value::Str(instr.u32(1));
        }
        Opcode::LoadNull => {
            pool.charge(WORD_BYTES, off)?;
            regs[usize::from(instr.u8(0))] = Value::Null;
        }
        Opcode::Mov => {
            // The copy materializes the source's deep size (ADR-0060).
            pool.charge_value(&regs[usize::from(instr.u8(1))], off)?;
            let val = regs[usize::from(instr.u8(1))].clone();
            regs[usize::from(instr.u8(0))] = val;
        }
        Opcode::Nop => {}
        _ => unreachable!(),
    }
    Ok(())
}

/// Resolves a relative jump offset (relative to the *next* instruction) to a
/// program index, or `IndexOutOfBounds` if it lands outside the program.
pub(crate) fn jump_target(
    instr: &Instruction,
    next_index: usize,
    offsets: &[u32],
    offset: i32,
) -> Result<usize, VmError> {
    // `offsets[next_index]` is the byte offset of the instruction immediately
    // after the jumping instruction, which is the anchor the offset is measured
    // from (Appendix E §E.4).
    let base = offsets
        .get(next_index)
        .copied()
        .ok_or_else(|| VmError::at(VmErrorKind::IndexOutOfBounds, instr.offset))?;
    let target_offset = i64::from(base) + i64::from(offset);
    let target = u32::try_from(target_offset)
        .map_err(|_| VmError::at(VmErrorKind::IndexOutOfBounds, instr.offset))?;
    offsets
        .iter()
        .position(|&o| o == target)
        .ok_or_else(|| VmError::at(VmErrorKind::IndexOutOfBounds, instr.offset))
}
