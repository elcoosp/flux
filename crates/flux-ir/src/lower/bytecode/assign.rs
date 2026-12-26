//! Signal writes and assignment lowering: `WRITE_SIGNAL`, `SET_FIELD`,
//! `LOAD_INT_CONST`, signal resolution, plain and record-field assignment
//! targets (FLUX-072 #4).

use flux_parser::{Expr, ExprKind};
use flux_syntax::opcode::raw;
use flux_syntax::{SignalId, Span};

use super::emitter::Emitter;
use super::error::HandlerCompileError;

impl Emitter<'_> {
    /// Emits `WRITE_SIGNAL signal_id(u32), src_reg(u8)` for an in-place list
    /// mutation (the mutated register is written back to the signal cell).
    pub(super) fn write_signal(&mut self, id: flux_syntax::SignalId, src: u8) {
        self.code.push(raw::WRITE_SIGNAL);
        self.code.extend_from_slice(&id.to_le_bytes());
        self.code.push(src);
    }

    /// Emits `SET_FIELD dst, idx, src` — writes `src` into field `idx` of the
    /// record in `dst` (Appendix E §E.1: `REG_U16_REG`, 4 operand bytes).
    pub(super) fn emit_set_field(&mut self, dst: u8, idx: u16, src: u8) {
        self.code.push(raw::SET_FIELD);
        self.code.push(dst);
        self.code.extend_from_slice(&idx.to_le_bytes());
        self.code.push(src);
    }

    /// Emits `LOAD_INT_CONST dst, imm` — loads an i64 immediate into a register.
    pub(super) fn emit_load_int_const(&mut self, dst: u8, imm: i64) {
        self.code.push(raw::LOAD_INT_CONST);
        self.code.push(dst);
        self.code.extend_from_slice(&imm.to_le_bytes());
    }
    pub(super) fn signal_of(
        &mut self,
        name: &str,
        span: Span,
    ) -> Result<SignalId, HandlerCompileError> {
        match self.scope.iter().find(|(n, _)| n == name) {
            Some((_, id)) => {
                if !self.captured.contains(id) {
                    self.captured.push(*id);
                }
                Ok(*id)
            }
            None => Err(HandlerCompileError::new(
                format!("`{name}` is not a state signal in scope"),
                span,
            )),
        }
    }

    /// Emits `target = value` where `target` is a signal name.
    pub(super) fn compile_assignment(
        &mut self,
        target: &str,
        value: &Expr,
    ) -> Result<(), HandlerCompileError> {
        let target_span = value.span;
        let target_id = self.signal_of(target, target_span)?;
        let dst = self.compile_value(value)?;
        // WRITE_SIGNAL signal_id(u32), src_reg(u8)
        self.code.push(raw::WRITE_SIGNAL);
        self.code.extend_from_slice(&target_id.to_le_bytes());
        self.code.push(dst);
        Ok(())
    }

    /// Compiles `record.field = value` where `record` is a signal or local
    /// holding a `Value::Record`. Reads the record, sets `field` at its
    /// canonical `PropIdx` (FNV-1a of the field name, `prop_index_for_name`),
    /// and writes the record back. This MUST match the GET_FIELD read side and
    /// the SET_FIELD emit in record construction, otherwise readers miss the
    /// written field (FLUX-072 #4).
    pub(super) fn compile_field_assignment(
        &mut self,
        base: &Expr,
        field: &str,
        value: &Expr,
        span: Span,
    ) -> Result<(), HandlerCompileError> {
        // Fields are keyed by their canonical `PropIdx`, not a type-checker
        // positional slot — records are stored canonical-keyed (Appendix C).
        let idx = self.intern_prop_index(field)?;

        // The record lives in a signal (e.g. `current.done` where `current` is a
        // state signal) or a local register (e.g. a `let task = …` binding).
        let value_reg = self.compile_value(value)?;
        match &base.kind {
            ExprKind::Ident(name) => {
                if let Ok(sig_id) = self.signal_of(&name.name, span) {
                    let rec_reg = self.alloc_reg()?;
                    self.code.push(raw::READ_SIGNAL);
                    self.code.push(rec_reg);
                    self.code.extend_from_slice(&sig_id.to_le_bytes());
                    self.emit_set_field(rec_reg, idx, value_reg);
                    self.write_signal(sig_id, rec_reg);
                    Ok(())
                } else if let Some(&local) = self.locals.get(&name.name) {
                    self.emit_set_field(local, idx, value_reg);
                    Ok(())
                } else {
                    Err(HandlerCompileError::new(
                        format!("`{}` is not a signal or local in scope", name.name),
                        span,
                    ))
                }
            }
            _ => Err(HandlerCompileError::new(
                "nested field assignment targets are not supported".to_owned(),
                span,
            )),
        }
    }
}
