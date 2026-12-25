//! Shared operand type-narrowing helpers for the opcode-family step functions.
//! Every helper faults with `TypeMismatch` (or `IndexOutOfBounds` for the
//! bounds-checked ones) exactly as the former monolithic `exec_tail` did.

use flux_syntax::{PropIdx, Value};

use crate::error::{VmError, VmErrorKind};

/// Truthiness for conditional jumps: only `Bool` is truthy; `Int` is a type
/// error (there is no implicit int→bool coercion), everything else is falsey.
pub(crate) fn truthy(v: &Value, off: u32) -> Result<bool, VmError> {
    match v {
        Value::Bool(b) => Ok(*b),
        Value::Int(_) => Err(VmError::at(VmErrorKind::TypeMismatch, off)),
        _ => Ok(false),
    }
}

pub(crate) fn expect_int(v: Value, off: u32) -> Result<i64, VmError> {
    v.as_int()
        .ok_or_else(|| VmError::at(VmErrorKind::TypeMismatch, off))
}

pub(crate) fn expect_float(v: Value, off: u32) -> Result<f64, VmError> {
    v.as_float()
        .ok_or_else(|| VmError::at(VmErrorKind::TypeMismatch, off))
}

pub(crate) fn expect_bool(v: Value, off: u32) -> Result<bool, VmError> {
    v.as_bool()
        .ok_or_else(|| VmError::at(VmErrorKind::TypeMismatch, off))
}

pub(crate) fn expect_ints(a: Value, b: Value, off: u32) -> Result<(i64, i64), VmError> {
    Ok((expect_int(a, off)?, expect_int(b, off)?))
}

pub(crate) fn expect_floats(a: Value, b: Value, off: u32) -> Result<(f64, f64), VmError> {
    Ok((expect_float(a, off)?, expect_float(b, off)?))
}

pub(crate) fn expect_bools(a: Value, b: Value, off: u32) -> Result<(bool, bool), VmError> {
    Ok((expect_bool(a, off)?, expect_bool(b, off)?))
}

pub(crate) fn expect_str(v: Value, off: u32) -> Result<flux_syntax::StringId, VmError> {
    v.as_str_id()
        .ok_or_else(|| VmError::at(VmErrorKind::TypeMismatch, off))
}

pub(crate) fn expect_strs(a: Value, b: Value, off: u32) -> Result<(u32, u32), VmError> {
    Ok((expect_str(a, off)?, expect_str(b, off)?))
}

pub(crate) fn expect_list(v: Value, off: u32) -> Result<Vec<Value>, VmError> {
    match v {
        Value::List(items) => Ok(items),
        _ => Err(VmError::at(VmErrorKind::TypeMismatch, off)),
    }
}

pub(crate) fn expect_lists(
    a: Value,
    b: Value,
    off: u32,
) -> Result<(Vec<Value>, Vec<Value>), VmError> {
    Ok((expect_list(a, off)?, expect_list(b, off)?))
}

/// The field list of a `Value::Record`: an ordered `(property, value)` list.
pub(crate) type RecordFields = Vec<(PropIdx, Value)>;

pub(crate) fn expect_records(
    a: Value,
    b: Value,
    off: u32,
) -> Result<(RecordFields, RecordFields), VmError> {
    match (a, b) {
        (Value::Record(x), Value::Record(y)) => Ok((x, y)),
        _ => Err(VmError::at(VmErrorKind::TypeMismatch, off)),
    }
}

pub(crate) fn expect_list_index(
    list: Value,
    idx: u8,
    off: u32,
) -> Result<(Vec<Value>, usize), VmError> {
    let items = expect_list(list, off)?;
    let i = usize::from(idx);
    if i >= items.len() {
        return Err(VmError::at(VmErrorKind::IndexOutOfBounds, off));
    }
    Ok((items, i))
}
