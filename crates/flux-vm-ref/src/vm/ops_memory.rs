//! Memory opcode family: record allocation/field access (`ALLOC_RECORD`,
//! `GET_FIELD`, `SET_FIELD`, `EXTRACT_FIELD`, `RECORD_EQ`) and list operations
//! (`ALLOC_LIST` … `LIST_REMOVE_ITEM`). Split out of the former monolithic
//! `exec_tail` dispatch (FLUX-088); every arm body is verbatim.
//!
//! Every arm that *materializes* a value — each `Value::clone`, plus the
//! slots `ALLOC_RECORD`/`ALLOC_LIST` reserve — charges the per-dispatch
//! allocation pool first (Appendix E §E.6 `MemoryExhausted`, ADR-0060), so a
//! program inside its gas budget cannot exhaust memory by growing containers
//! (`LIST_PUSH r0, r0` doubles the list per instruction).

use flux_syntax::opcode::Opcode;
use flux_syntax::{PropIdx, Value};

use super::expect::{expect_list, expect_list_index, expect_lists, expect_records};
use super::memory_pool::AllocationPool;
use crate::decode::Instruction;
use crate::error::{VmError, VmErrorKind};

/// `ALLOC_RECORD`/`GET_FIELD`/`SET_FIELD`/`RECORD_EQ`/`ALLOC_LIST`/
/// `LIST_PUSH`/`LIST_GET`/`LIST_LEN`/`LIST_CONCAT`/`LIST_INSERT`/
/// `LIST_REMOVE`/`LIST_CLEAR`/`LIST_REMOVE_ITEM`.
pub(crate) fn step(
    op: Opcode,
    instr: &Instruction,
    regs: &mut [Value; 16],
    off: u32,
    pool: &mut AllocationPool,
) -> Result<(), VmError> {
    match op {
        Opcode::AllocRecord => {
            let dst = usize::from(instr.u8(0));
            let count = usize::from(instr.u16(1));
            // Charge the reserved slots before allocating (ADR-0060; mirrors
            // the Kotlin host's `field_count * 8` charge).
            pool.charge(
                u64::from(instr.u16(1)) * super::memory_pool::WORD_BYTES,
                off,
            )?;
            // Reserve capacity only; fields are upserted by canonical
            // `PropIdx` via `SET_FIELD` (see `set_field`). Records are
            // keyed by `PropIdx`, not position, matching the wire layout.
            let fields = Vec::with_capacity(count);
            regs[dst] = Value::Record(fields);
        }
        Opcode::GetField => {
            let dst = usize::from(instr.u8(0));
            let idx = instr.u16(1);
            pool.charge_value(&regs[usize::from(instr.u8(3))], off)?;
            let obj = regs[usize::from(instr.u8(3))].clone();
            let field = get_field(obj, idx, off, pool)?;
            regs[dst] = field;
        }
        Opcode::SetField => {
            let obj = usize::from(instr.u8(0));
            let idx = instr.u16(1);
            pool.charge_value(&regs[usize::from(instr.u8(3))], off)?;
            let val = regs[usize::from(instr.u8(3))].clone();
            set_field(&mut regs[obj], idx, val, off)?;
        }
        Opcode::RecordEq => {
            pool.charge_value(&regs[usize::from(instr.u8(1))], off)?;
            pool.charge_value(&regs[usize::from(instr.u8(2))], off)?;
            let a = regs[usize::from(instr.u8(1))].clone();
            let b = regs[usize::from(instr.u8(2))].clone();
            let (x, y) = expect_records(a, b, off)?;
            regs[usize::from(instr.u8(0))] = Value::Bool(x == y);
        }
        Opcode::AllocList => {
            // Charge the reserved capacity before allocating (ADR-0060;
            // mirrors the Kotlin host's `cap * 8` charge).
            pool.charge(
                u64::from(instr.u16(1)) * super::memory_pool::WORD_BYTES,
                off,
            )?;
            let cap = instr.u16(1);
            regs[usize::from(instr.u8(0))] = Value::List(Vec::with_capacity(usize::from(cap)));
        }
        Opcode::ListPush => {
            let list = usize::from(instr.u8(0));
            // Charge the pushed value's deep size before cloning it into the
            // container — the `LIST_PUSH r0, r0` doubling vector (ADR-0060).
            pool.charge_value(&regs[usize::from(instr.u8(1))], off)?;
            let val = regs[usize::from(instr.u8(1))].clone();
            match &mut regs[list] {
                Value::List(items) => items.push(val),
                _ => return Err(VmError::at(VmErrorKind::TypeMismatch, off)),
            }
        }
        Opcode::ListGet => {
            let dst = usize::from(instr.u8(0));
            pool.charge_value(&regs[usize::from(instr.u8(1))], off)?;
            let (items, i) =
                expect_list_index(regs[usize::from(instr.u8(1))].clone(), instr.u8(2), off)?;
            pool.charge_value(&items[i], off)?;
            regs[dst] = items[i].clone();
        }
        Opcode::ListLen => {
            pool.charge_value(&regs[usize::from(instr.u8(1))], off)?;
            let items = expect_list(regs[usize::from(instr.u8(1))].clone(), off)?;
            regs[usize::from(instr.u8(0))] = Value::Int(items.len() as i64);
        }
        Opcode::ListConcat => {
            // The concat materializes a fresh list of `words(a) + words(b)`
            // nodes — charge both operands before cloning (ADR-0060).
            pool.charge_value(&regs[usize::from(instr.u8(1))], off)?;
            pool.charge_value(&regs[usize::from(instr.u8(2))], off)?;
            let a = regs[usize::from(instr.u8(1))].clone();
            let b = regs[usize::from(instr.u8(2))].clone();
            let (a, b) = expect_lists(a, b, off)?;
            let mut items = a.clone();
            items.extend(b.iter().cloned());
            regs[usize::from(instr.u8(0))] = Value::List(items);
        }
        Opcode::ListInsert => {
            // LIST_INSERT list(u8), idx(u8), val(u8) — audit C11: the
            // oracle read positions 2/3/1, one past the 3-byte operand
            // window, panicking on any compiled insert.
            let idx = usize::from(instr.u8(1));
            pool.charge_value(&regs[usize::from(instr.u8(2))], off)?;
            let val = regs[usize::from(instr.u8(2))].clone();
            let list = usize::from(instr.u8(0));
            match &mut regs[list] {
                Value::List(items) => {
                    if idx > items.len() {
                        return Err(VmError::at(VmErrorKind::IndexOutOfBounds, off));
                    }
                    items.insert(idx, val);
                }
                _ => return Err(VmError::at(VmErrorKind::TypeMismatch, off)),
            }
        }
        Opcode::ListRemove => {
            // LIST_REMOVE list(u8), idx(u8) — audit C11 (same off-by-one).
            let idx = usize::from(instr.u8(1));
            let list = usize::from(instr.u8(0));
            match &mut regs[list] {
                Value::List(items) => {
                    if idx >= items.len() {
                        return Err(VmError::at(VmErrorKind::IndexOutOfBounds, off));
                    }
                    items.remove(idx);
                }
                _ => return Err(VmError::at(VmErrorKind::TypeMismatch, off)),
            }
        }
        Opcode::ListClear => {
            let list = usize::from(instr.u8(0));
            if let Value::List(items) = &mut regs[list] {
                items.clear();
            } else {
                return Err(VmError::at(VmErrorKind::TypeMismatch, off));
            }
        }
        Opcode::ListRemoveItem => {
            let list = usize::from(instr.u8(0));
            pool.charge_value(&regs[usize::from(instr.u8(1))], off)?;
            let val = regs[usize::from(instr.u8(1))].clone();
            match &mut regs[list] {
                Value::List(items) => {
                    if let Some(pos) = items.iter().position(|item| *item == val) {
                        items.remove(pos);
                    }
                }
                _ => return Err(VmError::at(VmErrorKind::TypeMismatch, off)),
            }
        }
        _ => unreachable!(),
    }
    Ok(())
}

/// `GET_FIELD`/`EXTRACT_FIELD` shared read path.
///
/// Charges the materialized field value against `pool` (the caller has
/// already charged the record clone it passed in).
pub(crate) fn get_field(
    obj: Value,
    idx: u16,
    off: u32,
    pool: &mut AllocationPool,
) -> Result<Value, VmError> {
    if let Value::Null = obj {
        return Err(VmError::at(VmErrorKind::NullDereference, off));
    }
    match obj {
        Value::Record(fields) => {
            // Records are keyed by their canonical `PropIdx` (FNV-1a of the
            // field name, `prop_index_for_name`), matching the wire layout in
            // Appendix C and the static seed path. Look the field up by key
            // rather than position so a record built by VM opcodes (e.g.
            // `tasks.append(Task(label:, done:))`) uses the same indices the
            // host reads by — otherwise readers miss the field entirely
            // (FLUX-072 #4).
            let key = PropIdx::from(idx);
            let found = fields
                .iter()
                .find(|(k, _)| *k == key)
                .map(|(_, v)| v.clone())
                .ok_or_else(|| VmError::at(VmErrorKind::IndexOutOfBounds, off))?;
            pool.charge_value(&found, off)?;
            Ok(found)
        }
        _ => Err(VmError::at(VmErrorKind::TypeMismatch, off)),
    }
}

/// `SET_FIELD` write path: upsert by canonical `PropIdx` key (see `get_field`).
/// `ALLOC_RECORD` only reserves capacity; the first `SET_FIELD` for a key creates it.
pub(crate) fn set_field(obj: &mut Value, idx: u16, val: Value, off: u32) -> Result<(), VmError> {
    if let Value::Null = obj {
        return Err(VmError::at(VmErrorKind::NullDereference, off));
    }
    match obj {
        Value::Record(fields) => {
            let key = PropIdx::from(idx);
            if let Some(slot) = fields.iter_mut().find(|(k, _)| *k == key) {
                slot.1 = val;
            } else {
                fields.push((key, val));
            }
            Ok(())
        }
        _ => Err(VmError::at(VmErrorKind::TypeMismatch, off)),
    }
}
