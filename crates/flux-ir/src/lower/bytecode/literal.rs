//! Literal emission: integer/bool/float/string constant loads, typed equality
//! compares, and interpolated string literals (ADR-0043).

use flux_parser::{Expr, ExprKind};
use flux_syntax::Span;
use flux_syntax::opcode::raw;

use super::emitter::Emitter;
use super::error::HandlerCompileError;

impl Emitter<'_> {
    /// Emits a literal value load (LOAD_INT_CONST, LOAD_BOOL_CONST, etc.) into a
    /// fresh register, returning the register index.
    pub(super) fn emit_load_literal(&mut self, lit: &Expr) -> Result<u8, HandlerCompileError> {
        let r = self.alloc_reg()?;
        match &lit.kind {
            ExprKind::Int(i) => {
                self.code.push(raw::LOAD_INT_CONST);
                self.code.push(r);
                self.code.extend_from_slice(&i.to_le_bytes());
            }
            ExprKind::Bool(b) => {
                self.code.push(raw::LOAD_BOOL_CONST);
                self.code.push(r);
                self.code.push(u8::from(*b));
            }
            ExprKind::Float(f) => {
                self.code.push(raw::LOAD_FLOAT_CONST);
                self.code.push(r);
                self.code.extend_from_slice(&f.to_le_bytes());
            }
            ExprKind::Str(parts) => {
                // For match arm literals, handle simple string literals (no interpolation).
                let mut text = String::new();
                for part in parts {
                    match part {
                        flux_parser::StrPart::Text(t) => text.push_str(t),
                        flux_parser::StrPart::Interp(_) => {
                            return Err(HandlerCompileError::new(
                                "interpolated strings are not supported in match arm literals"
                                    .to_owned(),
                                lit.span,
                            ));
                        }
                        _ => {
                            return Err(HandlerCompileError::new(
                                "unsupported string part in match arm literal".to_owned(),
                                lit.span,
                            ));
                        }
                    }
                }
                let id = (self.str_interner)(&text);
                self.code.push(raw::LOAD_STR_CONST);
                self.code.push(r);
                self.code.extend_from_slice(&id.to_le_bytes());
            }
            other => {
                return Err(HandlerCompileError::new(
                    format!("unsupported literal for match arm load: {other:?}"),
                    lit.span,
                ));
            }
        }
        Ok(r)
    }

    /// Emits an equality comparison between two registers, returning the register
    /// holding the boolean result. Selects the opcode based on the literal's type.
    pub(super) fn emit_eq_compare(
        &mut self,
        lit_ty: &ExprKind,
        lhs: u8,
        rhs: u8,
    ) -> Result<u8, HandlerCompileError> {
        let eq_op = match lit_ty {
            ExprKind::Float(_) => raw::EQ_F64,
            ExprKind::Str(_) => raw::STR_EQ,
            ExprKind::Bool(_) => raw::BOOL_EQ,
            _ => raw::EQ_I64,
        };
        let out = self.alloc_reg()?;
        self.code.push(eq_op);
        self.code.push(out);
        self.code.push(lhs);
        self.code.push(rhs);
        Ok(out)
    }

    /// Compiles a string literal, including interpolations (ADR-0043).
    ///
    /// A literal with no interpolation collapses to a single `LOAD_STR_CONST`
    /// (the previous behaviour, byte-for-byte). Each interpolation compiles its
    /// expression, converts it with `TO_STRING`, and folds it into the running
    /// result with `STR_CONCAT`, so `"tapped {count} times"` evaluates against
    /// the live signal graph instead of collapsing to a placeholder.
    pub(super) fn compile_str(
        &mut self,
        parts: &[flux_parser::StrPart],
        span: Span,
    ) -> Result<u8, HandlerCompileError> {
        let mut result: Option<u8> = None;
        for part in parts {
            let piece = match part {
                flux_parser::StrPart::Text(text) => self.emit_str_const(text)?,
                flux_parser::StrPart::Interp(inner) => {
                    let value = self.compile_value(inner)?;
                    let rendered = self.alloc_reg()?;
                    // TO_STRING dst(u8), src(u8)
                    self.code.push(raw::TO_STRING);
                    self.code.push(rendered);
                    self.code.push(value);
                    rendered
                }
                // `StrPart` is `#[non_exhaustive]`: an unknown part cannot be
                // rendered, so the caller falls back to a thunk-less node
                // rather than emitting bytecode with a hole in it.
                _ => {
                    return Err(HandlerCompileError::new(
                        "unsupported string part in interpolated literal".to_owned(),
                        span,
                    ));
                }
            };
            result = Some(match result {
                None => piece,
                Some(left) => {
                    let dst = self.alloc_reg()?;
                    // STR_CONCAT dst(u8), a(u8), b(u8)
                    self.code.push(raw::STR_CONCAT);
                    self.code.push(dst);
                    self.code.push(left);
                    self.code.push(piece);
                    dst
                }
            });
        }
        // An empty literal (`""`) has no parts at all; it still needs a value.
        let _ = span;
        Ok(result.unwrap_or(self.emit_str_const("")?))
    }

    /// Emits `LOAD_STR_CONST` for `text`, interning it, and returns its register.
    pub(super) fn emit_str_const(&mut self, text: &str) -> Result<u8, HandlerCompileError> {
        let id = (self.str_interner)(text);
        let r = self.alloc_reg()?;
        // LOAD_STR_CONST dst(u8), str_id(u32)
        self.code.push(raw::LOAD_STR_CONST);
        self.code.push(r);
        self.code.extend_from_slice(&id.to_le_bytes());
        Ok(r)
    }
}
