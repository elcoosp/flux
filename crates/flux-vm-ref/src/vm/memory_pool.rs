//! The per-dispatch allocation pool backing `MemoryExhausted`
//! (Appendix E §E.6: "Allocation exceeds 16 MB pool → raise error").
//!
//! The gas meter (ADR-0021) bounds *instructions*, not *allocation*: a
//! program within its 100,000-instruction budget can still double a list's
//! size on every `LIST_PUSH` (`LIST_PUSH r0, r0` clones the list into itself)
//! and exhaust gigabytes of RSS. Both production hosts already enforce a byte
//! budget per dispatch (`FluxBytecodeVM.allocationBudget` in Swift,
//! `FluxBytecodeVM.MEMORY_CAP_BYTES` in Kotlin); the oracle enforced the
//! [`VmErrorKind::MemoryExhausted`] variant but never raised it — a gap the
//! `dispatch_cap` fuzz target proved with a 125-byte OOM artifact
//! (ADR-0060 records the evidence and the unified accounting rule).
//!
//! The rule (ADR-0060): every value the interpreter *materializes* — each
//! `Value::clone` an opcode performs, plus the slots `ALLOC_RECORD` /
//! `ALLOC_LIST` reserve — charges its deep word size (8 bytes per word) into
//! a per-dispatch pool. Crossing the ceiling faults with
//! [`VmErrorKind::MemoryExhausted`] at the offending instruction, mirroring
//! the hosts' accounting, before the allocation is performed.

use flux_syntax::Value;

use crate::error::{VmError, VmErrorKind};

/// The per-dispatch pool ceiling in bytes — the "16 MB pool" of Appendix E
/// §E.6, mirrored from `FluxBytecodeVM.allocationBudget` (Swift) and
/// `FluxBytecodeVM.MEMORY_CAP_BYTES` (Kotlin).
pub(crate) const POOL_BYTES: u64 = 16_000_000;

/// One semantic word of the pool model (ADR-0060): the slot a scalar value or
/// one list element occupies. The hosts charge 8 bytes per field/slot, so the
/// oracle's word is 8 bytes too.
pub(crate) const WORD_BYTES: u64 = 8;

/// The running per-dispatch allocation total. Fresh for every entry point
/// invocation (`run`, `run_resumable`, `resume` — the hosts restart the
/// counter per dispatch the same way, and `SuspendState` carries no counter).
pub(crate) struct AllocationPool {
    bytes: u64,
}

impl AllocationPool {
    /// Creates an empty pool for a fresh dispatch.
    pub(crate) const fn new() -> Self {
        Self { bytes: 0 }
    }

    /// Charges `bytes` into the pool.
    ///
    /// # Errors
    ///
    /// Returns [`VmErrorKind::MemoryExhausted`] at `off` when the running
    /// total reaches [`POOL_BYTES`] (`>=`, mirroring the Kotlin counter), so
    /// callers charge *before* allocating and never materialize past the pool.
    pub(crate) fn charge(&mut self, bytes: u64, off: u32) -> Result<(), VmError> {
        self.bytes = self.bytes.saturating_add(bytes);
        if self.bytes >= POOL_BYTES {
            return Err(VmError::at(VmErrorKind::MemoryExhausted, off));
        }
        Ok(())
    }

    /// Charges the deep word size of `value` — the allocation an opcode
    /// performs when it clones it into a register, the signal graph or a
    /// container.
    ///
    /// # Errors
    ///
    /// See [`AllocationPool::charge`].
    pub(crate) fn charge_value(&mut self, value: &Value, off: u32) -> Result<(), VmError> {
        self.charge(WORD_BYTES.saturating_mul(value_words(value)), off)
    }

    /// Charges `byte_len` rounded up to whole words — the accounting for
    /// string materializations (`STR_CONCAT`/`TO_STRING` append real text to
    /// the string table, not just a `StringId` word).
    ///
    /// # Errors
    ///
    /// See [`AllocationPool::charge`].
    pub(crate) fn charge_bytes(&mut self, byte_len: u64, off: u32) -> Result<(), VmError> {
        let words = byte_len.div_ceil(WORD_BYTES);
        self.charge(WORD_BYTES.saturating_mul(words), off)
    }
}

/// The pool ceiling expressed in words (8 bytes each).
pub(crate) const POOL_WORDS: u64 = POOL_BYTES / WORD_BYTES;

/// The deep semantic word size of `value` (ADR-0060): one word per scalar or
/// container header, one word per record prop-index slot, one word per child.
///
/// Iterative with an explicit heap stack so a deeply nested value cannot
/// overflow the call stack while being measured — a crash would defeat the
/// very bound this function enforces. The count early-exits just past
/// [`POOL_WORDS`]: the charge is going to fault anyway, and the cap bounds
/// the measurement work per opcode.
pub(crate) fn value_words(value: &Value) -> u64 {
    // Fast path: leaves carry no children and need no stack.
    match value {
        Value::List(_) | Value::Record(_) => {}
        _ => return 1,
    }
    let mut total: u64 = 0;
    let mut stack: Vec<&Value> = Vec::with_capacity(8);
    stack.push(value);
    while let Some(current) = stack.pop() {
        match current {
            Value::List(items) => {
                total = total.saturating_add(1);
                stack.extend(items.iter());
            }
            Value::Record(fields) => {
                total = total.saturating_add(1);
                for (_, field) in fields {
                    total = total.saturating_add(1);
                    stack.push(field);
                }
            }
            _ => total = total.saturating_add(1),
        }
        if total > POOL_WORDS {
            return POOL_WORDS + 1;
        }
    }
    total
}
