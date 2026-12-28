//! Comparison and boolean opcode family: `EQ/LT/GT/LTE/GTE` over ints and
//! floats, the boolean logic ops, and `IS_NULL`. Split out of the former
//! monolithic `exec_tail` dispatch (FLUX-088); every arm body is verbatim.

use flux_syntax::Value;
use flux_syntax::opcode::Opcode;

use super::expect::{expect_bool, expect_bools, expect_floats, expect_ints};
use super::memory_pool::AllocationPool;
use crate::decode::Instruction;
use crate::error::VmError;

/// `EQ_I64`/`LT_I64`/`GT_I64`/`LTE_I64`/`GTE_I64`.
pub(crate) fn int_compare(
    op: Opcode,
    instr: &Instruction,
    regs: &mut [Value; 16],
    off: u32,
    pool: &mut AllocationPool,
) -> Result<(), VmError> {
    let dst = usize::from(instr.u8(0));
    // Operand clones materialize their deep size (ADR-0060).
    pool.charge_value(&regs[usize::from(instr.u8(1))], off)?;
    pool.charge_value(&regs[usize::from(instr.u8(2))], off)?;
    let a = regs[usize::from(instr.u8(1))].clone();
    let b = regs[usize::from(instr.u8(2))].clone();
    let (x, y) = expect_ints(a, b, off)?;
    let r = match op {
        Opcode::EqI64 => x == y,
        Opcode::LtI64 => x < y,
        Opcode::GtI64 => x > y,
        Opcode::LteI64 => x <= y,
        Opcode::GteI64 => x >= y,
        _ => unreachable!(),
    };
    regs[dst] = Value::Bool(r);
    Ok(())
}

/// `EQ_F64`/`LT_F64`/`GT_F64`.
pub(crate) fn float_compare(
    op: Opcode,
    instr: &Instruction,
    regs: &mut [Value; 16],
    off: u32,
    pool: &mut AllocationPool,
) -> Result<(), VmError> {
    let dst = usize::from(instr.u8(0));
    pool.charge_value(&regs[usize::from(instr.u8(1))], off)?;
    pool.charge_value(&regs[usize::from(instr.u8(2))], off)?;
    let a = regs[usize::from(instr.u8(1))].clone();
    let b = regs[usize::from(instr.u8(2))].clone();
    let (x, y) = expect_floats(a, b, off)?;
    let r = match op {
        Opcode::EqF64 => x == y,
        Opcode::LtF64 => x < y,
        Opcode::GtF64 => x > y,
        _ => unreachable!(),
    };
    regs[dst] = Value::Bool(r);
    Ok(())
}

/// `AND_BOOL`/`OR_BOOL`/`NOT_BOOL`/`BOOL_EQ` (T-215: `BOOL_EQ` is a distinct
/// opcode and part of `Opcode::ALL`).
pub(crate) fn bool_logic(
    op: Opcode,
    instr: &Instruction,
    regs: &mut [Value; 16],
    off: u32,
    pool: &mut AllocationPool,
) -> Result<(), VmError> {
    let dst = usize::from(instr.u8(0));
    let r = match op {
        Opcode::AndBool => {
            pool.charge_value(&regs[usize::from(instr.u8(1))], off)?;
            pool.charge_value(&regs[usize::from(instr.u8(2))], off)?;
            let (x, y) = expect_bools(
                regs[usize::from(instr.u8(1))].clone(),
                regs[usize::from(instr.u8(2))].clone(),
                off,
            )?;
            x && y
        }
        Opcode::OrBool => {
            pool.charge_value(&regs[usize::from(instr.u8(1))], off)?;
            pool.charge_value(&regs[usize::from(instr.u8(2))], off)?;
            let (x, y) = expect_bools(
                regs[usize::from(instr.u8(1))].clone(),
                regs[usize::from(instr.u8(2))].clone(),
                off,
            )?;
            x || y
        }
        Opcode::NotBool => {
            pool.charge_value(&regs[usize::from(instr.u8(1))], off)?;
            let v = expect_bool(regs[usize::from(instr.u8(1))].clone(), off)?;
            !v
        }
        Opcode::BoolEq => {
            pool.charge_value(&regs[usize::from(instr.u8(1))], off)?;
            pool.charge_value(&regs[usize::from(instr.u8(2))], off)?;
            let (x, y) = expect_bools(
                regs[usize::from(instr.u8(1))].clone(),
                regs[usize::from(instr.u8(2))].clone(),
                off,
            )?;
            x == y
        }
        _ => unreachable!(),
    };
    regs[dst] = Value::Bool(r);
    Ok(())
}

/// `IS_NULL` — FLUX-053 null-safe access. Sets `dst` to `true` iff `src`
/// holds the `Null` value — the one null-distinguishing test `truthy` cannot
/// provide (both `Null` and `Int(0)` are falsey).
pub(crate) fn is_null(
    instr: &Instruction,
    regs: &mut [Value; 16],
    off: u32,
    pool: &mut AllocationPool,
) -> Result<(), VmError> {
    pool.charge_value(&regs[usize::from(instr.u8(1))], off)?;
    let src = regs[usize::from(instr.u8(1))].clone();
    let is_null = matches!(src, Value::Null);
    regs[usize::from(instr.u8(0))] = Value::Bool(is_null);
    Ok(())
}
