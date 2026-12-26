//! List and record allocation opcodes plus the built-in list-method
//! lowering (`append`/`insert`/`remove`/`removeAt`/`clear`/`isEmpty`/`length`,
//! FLUX-072).

use flux_syntax::Span;
use flux_syntax::opcode::raw;

use super::capability::ListMethod;
use super::emitter::Emitter;
use super::error::HandlerCompileError;

impl Emitter<'_> {
    /// Emits `ALLOC_RECORD dst, count` — allocates a record with `count` fields
    /// (all `Null` initially), used as the thunk's result container.
    pub(super) fn emit_alloc_record(&mut self, dst: u8, count: u16) {
        self.code.push(raw::ALLOC_RECORD);
        self.code.push(dst);
        self.code.extend_from_slice(&count.to_le_bytes());
    }

    /// Emits `ALLOC_LIST dst, cap` — allocates an empty list with `cap` capacity.
    pub(super) fn emit_alloc_list(&mut self, dst: u8, cap: u16) {
        self.code.push(raw::ALLOC_LIST);
        self.code.push(dst);
        self.code.extend_from_slice(&cap.to_le_bytes());
    }

    /// Emits `LIST_PUSH list(u8), val(u8)` — appends `val` to the list in `list`.
    pub(super) fn emit_list_push(&mut self, list: u8, val: u8) {
        self.code.push(raw::LIST_PUSH);
        self.code.push(list);
        self.code.push(val);
    }

    /// Emits `LIST_LEN dst(u8), list(u8)` — length of `list`.
    pub(super) fn emit_list_len(&mut self, dst: u8, list: u8) {
        self.code.push(raw::LIST_LEN);
        self.code.push(dst);
        self.code.push(list);
    }
    /// Compiles a `base.method(args)` list operation, where `base` is a list
    /// signal in scope. Mutating methods read the signal, apply the opcode, and
    /// write the list back; query methods leave a boolean/int result register.
    pub(super) fn compile_list_method(
        &mut self,
        signal: &str,
        method: ListMethod,
        arg_regs: &[u8],
        span: Span,
    ) -> Result<u8, HandlerCompileError> {
        let sig_id = self.signal_of(signal, span)?;
        // Read the current list value into a register we can mutate.
        let list_reg = self.alloc_reg()?;
        self.code.push(raw::READ_SIGNAL);
        self.code.push(list_reg);
        self.code.extend_from_slice(&sig_id.to_le_bytes());

        match method {
            ListMethod::Append => {
                let val = arg_regs.first().copied().ok_or_else(|| {
                    HandlerCompileError::new("`append` expects one argument".to_owned(), span)
                })?;
                self.emit_list_push(list_reg, val);
                self.write_signal(sig_id, list_reg);
                Ok(list_reg)
            }
            ListMethod::Insert => {
                let at = arg_regs.first().copied().ok_or_else(|| {
                    HandlerCompileError::new("`insert` expects (index, item)".to_owned(), span)
                })?;
                let val = arg_regs.get(1).copied().ok_or_else(|| {
                    HandlerCompileError::new("`insert` expects (index, item)".to_owned(), span)
                })?;
                self.emit_list_insert(list_reg, at, val);
                self.write_signal(sig_id, list_reg);
                Ok(list_reg)
            }
            ListMethod::Remove => {
                let val = arg_regs.first().copied().ok_or_else(|| {
                    HandlerCompileError::new("`remove` expects one argument".to_owned(), span)
                })?;
                self.code.push(raw::LIST_REMOVE_ITEM);
                self.code.push(list_reg);
                self.code.push(val);
                self.write_signal(sig_id, list_reg);
                Ok(list_reg)
            }
            ListMethod::RemoveAt => {
                let at = arg_regs.first().copied().ok_or_else(|| {
                    HandlerCompileError::new("`removeAt` expects one argument".to_owned(), span)
                })?;
                self.emit_list_remove(list_reg, at);
                self.write_signal(sig_id, list_reg);
                Ok(list_reg)
            }
            ListMethod::Clear => {
                self.code.push(raw::LIST_CLEAR);
                self.code.push(list_reg);
                self.write_signal(sig_id, list_reg);
                Ok(list_reg)
            }
            ListMethod::IsEmpty => {
                let len = self.alloc_reg()?;
                self.emit_list_len(len, list_reg);
                let zero = self.alloc_reg()?;
                // Load the 0 constant BEFORE the compare: `EQ_I64` is a
                // REG_REG_REG opcode, so the previously-emitted trailing
                // `LOAD_INT_CONST` opcode byte was consumed as the compare's
                // third operand and every subsequent instruction decoded
                // misaligned (audit round-21).
                self.code.push(raw::LOAD_INT_CONST);
                self.code.push(zero);
                self.code.extend_from_slice(&0i64.to_le_bytes());
                let out = self.alloc_reg()?;
                // `isEmpty` == (length == 0).
                self.code.push(raw::EQ_I64);
                self.code.push(out);
                self.code.push(len);
                self.code.push(zero);
                Ok(out)
            }
            ListMethod::Length => {
                let len = self.alloc_reg()?;
                self.emit_list_len(len, list_reg);
                Ok(len)
            }
        }
    }

    /// Emits `LIST_INSERT list(u8), idx(u8), val(u8)`.
    pub(super) fn emit_list_insert(&mut self, list: u8, idx: u8, val: u8) {
        self.code.push(raw::LIST_INSERT);
        self.code.push(list);
        self.code.push(idx);
        self.code.push(val);
    }

    /// Emits `LIST_REMOVE list(u8), idx(u8)`.
    pub(super) fn emit_list_remove(&mut self, list: u8, idx: u8) {
        self.code.push(raw::LIST_REMOVE);
        self.code.push(list);
        self.code.push(idx);
    }
}
