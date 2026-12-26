//! Block control flow and jump backpatching: `compile_block_or_expr`,
//! `compile_block`, and the `JUMP`/`COND_JUMP(_NOT)` placeholder + patch pair
//! (audit H14: checked i32 jump targets).

use flux_parser::{Block, BlockItem, Expr, ExprKind};
use flux_syntax::Span;
use flux_syntax::opcode::raw;

use super::emitter::Emitter;
use super::error::HandlerCompileError;

impl Emitter<'_> {
    /// Emits a block or a bare expression as a statement sequence.
    pub(super) fn compile_block_or_expr(&mut self, expr: &Expr) -> Result<(), HandlerCompileError> {
        match &expr.kind {
            ExprKind::Lambda { params, body } if params.is_empty() => self.compile_block(body),
            _ => self.compile_expr_stmt(expr),
        }
    }

    /// Emits every item of `block` as a statement.
    pub(super) fn compile_block(&mut self, block: &Block) -> Result<(), HandlerCompileError> {
        for item in &block.items {
            self.push_watermark();
            match item {
                BlockItem::State(decl) => {
                    self.compile_assignment(&decl.name.name, &decl.init)?;
                }
                BlockItem::Expr(expr) => {
                    self.compile_expr_stmt(expr)?;
                }
                _ => {
                    return Err(HandlerCompileError::new(
                        "unsupported statement in handler body".to_owned(),
                        block.span,
                    ));
                }
            }
            self.pop_watermark();
        }
        Ok(())
    }

    /// Reserves a jump instruction (`JUMP` or `COND_JUMP(_NOT)`) with an
    /// unbackpatched i32 operand, returning the index of the instruction and its
    /// total byte length so it can be patched by [`patch_jump`] once the target is
    /// known.
    ///
    /// Reserves a jump instruction (`JUMP` or `COND_JUMP(_NOT)`) with an
    /// unbackpatched i32 operand, returning `(instruction_index,
    /// target_byte_offset, instruction_len)` so it can be patched by
    /// [`patch_jump`] once the target is known.
    ///
    /// `JUMP` and `COND_JUMP(_NOT)` share the same wire layout —
    /// `op(u8) + reg(u8) + i32 target(4)` = 6 bytes — and the VM decoder reads
    /// the target as a relative i32 anchored at the *next* instruction's byte
    /// offset (see `jump_target` in the reference VM). The i32 target sits at
    /// absolute offset `instruction_index + 2` (after op + reg).
    pub(super) fn jump_placeholder(&mut self, opcode: u8, reg: u8) -> (usize, usize, usize) {
        let index = self.code.len();
        let len = match opcode {
            raw::JUMP => 5,
            raw::COND_JUMP | raw::COND_JUMP_NOT => 6,
            // Only jump opcodes are passed here; any other value is a bug.
            _ => unreachable!("jump_placeholder called with non-jump opcode {opcode:#x}"),
        };
        // `JUMP` (`I32`) carries its i32 target at operand offset 0 →
        // absolute `index + 1`. `COND_JUMP(_NOT)` (`REG_U32`) carries its i32
        // target at operand offset 1 → absolute `index + 2`.
        let target_byte_offset = if opcode == raw::JUMP {
            index + 1
        } else {
            index + 2
        };
        self.code.push(opcode);
        // Only COND_JUMP(_NOT) carry a reg operand; JUMP's first operand is the i32.
        if opcode != raw::JUMP {
            self.code.push(reg);
        }
        // Reserve 4 bytes for the relative i32 target.
        self.code.extend_from_slice(&[0u8; 4]);
        debug_assert_eq!(self.code.len() - index, len);
        (index, target_byte_offset, len)
    }

    /// Backpatches the i32 target of a jump instruction emitted by
    /// [`jump_placeholder`].
    ///
    /// The target is relative to the *next* instruction's byte offset, mirroring
    /// the VM decoder's `jump_target` (which adds `instr.offset + instr_len` to
    /// the stored offset). A forward jump to later code is positive; a backward
    /// jump to earlier code is negative.
    ///
    /// Errors if the relative offset does not fit in the wire's signed `i32`
    /// operand (audit H14 / Tier-2). The previous `as i32` cast silently
    /// truncated on a >2 GiB handler body, so the VM's `JUMP` landed at a
    /// wrong byte offset; the conversion is now checked and the developer
    /// gets a compile error instead. Unreachable in practice — a single
    /// handler exceeding 2 GiB of bytecode is a program-shape error, not a
    /// realistic size — but the encode is now total.
    pub(super) fn patch_jump(
        &mut self,
        (index, target_byte_offset, len): (usize, usize, usize),
    ) -> Result<(), HandlerCompileError> {
        // The VM anchors the relative offset at the next instruction's byte
        // offset (`index + instr_len`).
        let next_offset = index + len;
        let delta = self.code.len() as i64 - next_offset as i64;
        let target = i32::try_from(delta).map_err(|_| {
            HandlerCompileError::new(
                format!(
                    "handler body exceeds the i32 jump-offset operand \
                     (relative offset {delta} bytes; max {} bytes)",
                    i32::MAX
                ),
                Span::new(0, 0, 0),
            )
        })?;
        let bytes = target.to_le_bytes();
        self.code[target_byte_offset..target_byte_offset + 4].copy_from_slice(&bytes);
        Ok(())
    }
}
