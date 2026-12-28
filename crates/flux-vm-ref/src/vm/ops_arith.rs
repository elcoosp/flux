//! Arithmetic opcode family: integer/float `ADD`/`SUB`/`MUL`/`DIV`/`MOD`, the
//! two negations, and the int↔float conversions. Split out of the former
//! monolithic `exec_tail` dispatch (FLUX-088); every arm body is verbatim.

use flux_syntax::Value;
use flux_syntax::opcode::Opcode;

use super::expect::{expect_float, expect_floats, expect_int};
use super::memory_pool::AllocationPool;
use crate::decode::Instruction;
use crate::error::{VmError, VmErrorKind};

/// `ADD_I64`/`SUB_I64`/`MUL_I64`/`DIV_I64`/`MOD_I64` (ADR-0023: `DIV`/`MOD` by
/// zero raise `DivByZero`; the rest wrap like the host runtimes).
pub(crate) fn int_arith(
    op: Opcode,
    instr: &Instruction,
    regs: &mut [Value; 16],
    off: u32,
    pool: &mut AllocationPool,
) -> Result<(), VmError> {
    let dst = usize::from(instr.u8(0));
    // Operand clones materialize their deep size (ADR-0060) — charge both
    // before cloning, including the type-confused case where a register
    // holds a container the arith op will reject.
    pool.charge_value(&regs[usize::from(instr.u8(1))], off)?;
    pool.charge_value(&regs[usize::from(instr.u8(2))], off)?;
    let a = regs[usize::from(instr.u8(1))].clone();
    let b = regs[usize::from(instr.u8(2))].clone();
    let (x, y) = super::expect::expect_ints(a, b, off)?;
    let r = match op {
        Opcode::AddI64 => x.wrapping_add(y),
        Opcode::SubI64 => x.wrapping_sub(y),
        Opcode::MulI64 => x.wrapping_mul(y),
        Opcode::DivI64 => {
            if y == 0 {
                return Err(VmError::at(VmErrorKind::DivByZero, off));
            }
            x.wrapping_div(y)
        }
        Opcode::ModI64 => {
            if y == 0 {
                return Err(VmError::at(VmErrorKind::DivByZero, off));
            }
            x.wrapping_rem(y)
        }
        _ => unreachable!(),
    };
    regs[dst] = Value::Int(r);
    Ok(())
}

/// `NEG_I64` — wrapping negation.
pub(crate) fn neg_int(
    instr: &Instruction,
    regs: &mut [Value; 16],
    off: u32,
    pool: &mut AllocationPool,
) -> Result<(), VmError> {
    let dst = usize::from(instr.u8(0));
    pool.charge_value(&regs[usize::from(instr.u8(1))], off)?;
    let v = expect_int(regs[usize::from(instr.u8(1))].clone(), off)?;
    // Audit fix: `i64::MIN.wrapping_neg()` is `i64::MIN` under
    // two's-complement, matching the wrapping_add/sub/mul policy
    // used by the arithmetic ops above. Plain `-v` panics in
    // debug builds on a crafted `LOAD_INT_CONST i64::MIN`.
    regs[dst] = Value::Int(v.wrapping_neg());
    Ok(())
}

/// `ADD_F64`/`SUB_F64`/`MUL_F64`/`DIV_F64` (`DIV` is IEEE, ADR-0023).
pub(crate) fn float_arith(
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
        Opcode::AddF64 => x + y,
        Opcode::SubF64 => x - y,
        Opcode::MulF64 => x * y,
        Opcode::DivF64 => fdiv(x, y),
        _ => unreachable!(),
    };
    regs[dst] = Value::Float(r);
    Ok(())
}

/// `NEG_F64`.
pub(crate) fn neg_float(
    instr: &Instruction,
    regs: &mut [Value; 16],
    off: u32,
    pool: &mut AllocationPool,
) -> Result<(), VmError> {
    let dst = usize::from(instr.u8(0));
    pool.charge_value(&regs[usize::from(instr.u8(1))], off)?;
    let v = expect_float(regs[usize::from(instr.u8(1))].clone(), off)?;
    regs[dst] = Value::Float(-v);
    Ok(())
}

/// `I64_TO_F64`.
pub(crate) fn int_to_float(
    instr: &Instruction,
    regs: &mut [Value; 16],
    off: u32,
    pool: &mut AllocationPool,
) -> Result<(), VmError> {
    let dst = usize::from(instr.u8(0));
    pool.charge_value(&regs[usize::from(instr.u8(1))], off)?;
    let v = expect_int(regs[usize::from(instr.u8(1))].clone(), off)?;
    regs[dst] = Value::Float(v as f64);
    Ok(())
}

/// `F64_TO_I64`.
pub(crate) fn float_to_int(
    instr: &Instruction,
    regs: &mut [Value; 16],
    off: u32,
    pool: &mut AllocationPool,
) -> Result<(), VmError> {
    let dst = usize::from(instr.u8(0));
    pool.charge_value(&regs[usize::from(instr.u8(1))], off)?;
    let v = expect_float(regs[usize::from(instr.u8(1))].clone(), off)?;
    regs[dst] = Value::Int(v as i64);
    Ok(())
}

/// IEEE-754 division: `x/0.0` is `±inf` (ADR-0023), never an error.
///
/// Sign of the result when the divisor is ±0 follows the XOR of operand
/// signs, so `1.0 / -0.0 = -inf` and `-1.0 / -0.0 = +inf` (audit P3: the
/// old `x >= 0.0` check ignored −0.0's sign). `0.0 / ±0.0` is `NaN`.
pub(crate) fn fdiv(x: f64, y: f64) -> f64 {
    if y == 0.0 {
        if x.is_nan() || x == 0.0 {
            return f64::NAN;
        }
        return if x.is_sign_positive() == y.is_sign_positive() {
            f64::INFINITY
        } else {
            f64::NEG_INFINITY
        };
    }
    x / y
}
