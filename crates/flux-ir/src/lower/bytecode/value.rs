//! Value-expression compilation: the register-producing dispatcher for
//! literals, signal reads, field access, list/record literals, typed binary
//! operators (T-103), `await` (audit P2.14) and optional chaining
//! (FLUX-053 / ADR-0051).

use flux_parser::{BinOp, Expr, ExprKind};
use flux_syntax::TypeKind;
use flux_syntax::opcode::raw;

use crate::lower::ids::{ExprNodeKind, expr_node_id};

use super::emitter::Emitter;
use super::error::{HandlerCompileError, narrow_count};

impl Emitter<'_> {
    /// Compiles `expr` into a register, returning the register holding its
    /// value. Emits READ_SIGNAL for signal references and the appropriate
    /// arithmetic opcode for binary expressions.
    pub(super) fn compile_value(&mut self, expr: &Expr) -> Result<u8, HandlerCompileError> {
        self.current_span = expr.span;
        match &expr.kind {
            ExprKind::Int(i) => {
                let r = self.alloc_reg()?;
                // LOAD_INT_CONST dst(u8), imm(i64)
                self.code.push(raw::LOAD_INT_CONST);
                self.code.push(r);
                self.code.extend_from_slice(&i.to_le_bytes());
                Ok(r)
            }
            ExprKind::Bool(b) => {
                let r = self.alloc_reg()?;
                self.code.push(raw::LOAD_BOOL_CONST);
                self.code.push(r);
                self.code.push(u8::from(*b));
                Ok(r)
            }
            ExprKind::Float(f) => {
                let r = self.alloc_reg()?;
                // LOAD_FLOAT_CONST dst(u8), imm(f64)
                self.code.push(raw::LOAD_FLOAT_CONST);
                self.code.push(r);
                self.code.extend_from_slice(&f.to_le_bytes());
                Ok(r)
            }
            ExprKind::Str(parts) => self.compile_str(parts, expr.span),
            ExprKind::Ident(ident) => {
                // A `$name` identifier is a two-way binding sigil; strip the `$`
                // and resolve the underlying signal `name` (FLUX-072 #4).
                let raw = if ident.name.starts_with('$') {
                    &ident.name[1..]
                } else {
                    &ident.name
                };
                // A locally-bound `let` name shadows the signal scope.
                if let Some(&reg) = self.locals.get(raw) {
                    return Ok(reg);
                }
                let id = self.signal_of(raw, ident.span)?;
                let r = self.alloc_reg()?;
                // READ_SIGNAL dst(u8), signal_id(u32)
                self.code.push(raw::READ_SIGNAL);
                self.code.push(r);
                self.code.extend_from_slice(&id.to_le_bytes());
                Ok(r)
            }
            ExprKind::Call { .. } => self.compile_call(expr),
            // A field access used as a value (`base.field` not in call position)
            // — compile the receiver and read the field. Method calls resolve
            // through `compile_call` (the `Field` is the callee there).
            ExprKind::Field { base, field } => {
                let base_reg = self.compile_value(base)?;
                let r = self.alloc_reg()?;
                // GET_FIELD dst(u8), idx(u16), src(u8). The field index is the
                // canonical `PropIdx` derived from the field name
                // (`prop_index_for_name`), which is exactly what the SET_FIELD
                // write side emits and what records are keyed by (Appendix C,
                // FLUX-072 #4). Records are NOT stored positionally, so we must
                // not use the type checker's positional `field_indices` here.
                let idx = self.intern_prop_index(&field.name)?;
                self.code.push(raw::GET_FIELD);
                self.code.push(r);
                self.code.extend_from_slice(&idx.to_le_bytes());
                self.code.push(base_reg);
                Ok(r)
            }
            // A list literal `[a, b, c]` → ALLOC_LIST + LIST_PUSH per element.
            ExprKind::List(items) => {
                let dst = self.alloc_reg()?;
                let cap = narrow_count(items.len().max(1), "list item", expr.span)?;
                self.emit_alloc_list(dst, cap);
                for item in items {
                    let v = self.compile_value(item)?;
                    self.emit_list_push(dst, v);
                }
                Ok(dst)
            }
            // An anonymous record literal `{ x: 1, y: 2 }` → ALLOC_RECORD + SET_FIELD
            // per field. Named record construction (`Task(label: …)`) arrives as a
            // `Call` and is handled by `compile_call`. Fields are keyed by their
            // canonical `PropIdx` (`prop_index_for_name`) so they agree with the
            // static seed path and the GET_FIELD read side (FLUX-072 #4).
            ExprKind::Record { fields, .. } => {
                let dst = self.alloc_reg()?;
                let count = narrow_count(fields.len(), "record field", expr.span)?;
                self.emit_alloc_record(dst, count);
                for (name, value) in fields.iter() {
                    let v = self.compile_value(value)?;
                    let idx: u16 = self.intern_prop_index(&name.name)?;
                    self.emit_set_field(dst, idx, v);
                }
                Ok(dst)
            }
            ExprKind::Binary { op, lhs, rhs } => {
                let a = self.compile_value(lhs)?;
                let b = self.compile_value(rhs)?;
                // T-103: select the opcode family from the type checker's
                // inferred type of `lhs` (the operand), not from a syntactic
                // heuristic.  When the type is absent (un-typed call site,
                // e.g. `state = state + 1` where `state` was initialised with
                // an Int default and never type-checked in-handler) fall back
                // to the Int opcode — preserves backward compatibility.
                let lhs_id = expr_node_id(lhs, ExprNodeKind::Primitive);
                let operand_ty = self.metadata.expr_types.get(&lhs_id);
                let is_float = matches!(operand_ty, Some(TypeKind::Float));

                let dst = self.alloc_reg()?;
                let opcode = match op {
                    BinOp::Add => match operand_ty {
                        Some(TypeKind::Float) => raw::ADD_F64,
                        Some(TypeKind::String) => raw::STR_CONCAT,
                        // The type checker admits `List + List` (list concat,
                        // the `messages = messages + [msg]` idiom) and the ISA
                        // defines LIST_CONCAT for it — mapping it to the Int
                        // add faulted at runtime with TypeMismatch.
                        Some(TypeKind::List(_)) => raw::LIST_CONCAT,
                        _ => raw::ADD_I64,
                    },
                    BinOp::Sub => {
                        if is_float {
                            raw::SUB_F64
                        } else {
                            raw::SUB_I64
                        }
                    }
                    BinOp::Mul => {
                        if is_float {
                            raw::MUL_F64
                        } else {
                            raw::MUL_I64
                        }
                    }
                    BinOp::Div => {
                        if is_float {
                            raw::DIV_F64
                        } else {
                            raw::DIV_I64
                        }
                    }
                    BinOp::Rem => raw::MOD_I64,
                    BinOp::Eq => match operand_ty {
                        Some(TypeKind::Float) => raw::EQ_F64,
                        Some(TypeKind::Bool) => raw::BOOL_EQ,
                        Some(TypeKind::String) => raw::STR_EQ,
                        _ => raw::EQ_I64,
                    },
                    BinOp::Ne => match operand_ty {
                        Some(TypeKind::Float) => raw::EQ_F64,
                        Some(TypeKind::Bool) => raw::BOOL_EQ,
                        Some(TypeKind::String) => raw::STR_EQ,
                        _ => raw::EQ_I64,
                    },
                    BinOp::Lt => {
                        if is_float {
                            raw::LT_F64
                        } else {
                            raw::LT_I64
                        }
                    }
                    BinOp::Gt => {
                        if is_float {
                            raw::GT_F64
                        } else {
                            raw::GT_I64
                        }
                    }
                    // Float `<=`/`>=`: the ISA has no LTE_F64 / GTE_F64.
                    // Emit the complementary comparison and negate with
                    // NOT_BOOL (a <= b  ≡  !(a > b),  a >= b  ≡  !(a < b)).
                    // See Appendix E §E.2 "ISA gap: missing Float <=/>= ops".
                    BinOp::Le => {
                        if is_float {
                            raw::GT_F64
                        } else {
                            raw::LTE_I64
                        }
                    }
                    BinOp::Ge => {
                        if is_float {
                            raw::LT_F64
                        } else {
                            raw::GTE_I64
                        }
                    }
                    BinOp::And => raw::AND_BOOL,
                    BinOp::Or => raw::OR_BOOL,
                    _ => {
                        return Err(HandlerCompileError::new(
                            "unsupported operator in handler".to_owned(),
                            expr.span,
                        ));
                    }
                };
                self.code.push(opcode);
                self.code.push(dst);
                self.code.push(a);
                self.code.push(b);
                // `Ne` negates its `Eq` opcode; float `<=`/`>=` negate the
                // complementary comparison (no LTE_F64/GTE_F64 in the ISA).
                let negate =
                    matches!(op, BinOp::Ne) || (is_float && matches!(op, BinOp::Le | BinOp::Ge));
                if negate {
                    let negated = self.alloc_reg()?;
                    self.code.push(raw::NOT_BOOL);
                    self.code.push(negated);
                    self.code.push(dst);
                    Ok(negated)
                } else {
                    Ok(dst)
                }
            }
            ExprKind::Await(inner) => {
                // Compile the future expression into a register, then suspend the
                // handler with `AWAIT`. The VM captures the continuation and, on
                // resume, deposits the resolved value into `r0` (see flux-vm-ref).
                // Audit P2.14: MOV the result out of r0 into a fresh register so
                // a second `await` in the same expression (e.g. `await f() + await
                // g()`) does not clobber the first result before the ADD reads it.
                let fut = self.compile_value(inner)?;
                // FLUX-070: a manifest-async capability call already ends with
                // its own tail `AWAIT` (ADR-0045 §3) — re-awaiting the register
                // now holding the resolved value would fault, so the `await`
                // collapses. `fut` is the call's fresh result register, not r0.
                if super::capability::is_idl_async_capability_call(inner) {
                    return Ok(fut);
                }
                // AWAIT result_reg(u8)=0, future_reg(u8)
                self.code.push(raw::AWAIT);
                self.code.push(0u8);
                self.code.push(fut);
                let out = self.alloc_reg()?;
                self.code.push(raw::MOV);
                self.code.push(out);
                self.code.push(0u8);
                Ok(out)
            }
            // Null-safe field access `base?.field` (FLUX-053 / ADR-0051).
            //
            // Desugars to a value-form `if (IS_NULL base) then Null else
            // base.field`: the chain short-circuits to `Null` when `base` is
            // `Null`, otherwise it performs the ordinary `GET_FIELD`. The result
            // is therefore always a value (never a null-dereference fault), which
            // the runtime models as `Option[...]` (ADR-0051).
            ExprKind::OptField { base, field } => {
                let base_reg = self.compile_value(base)?;
                let out = self.alloc_reg()?;
                // `is_null = base == Null` (the null-distinguishing test the
                // `truthy`-based `if` cannot express — `Int(0)` is also falsey).
                let is_null = self.alloc_reg()?;
                self.code.push(raw::IS_NULL);
                self.code.push(is_null);
                self.code.push(base_reg);
                // `COND_JUMP_NOT is_null` falls through (base IS null → out =
                // Null) and jumps to the `else` (field-read) branch only when
                // `is_null` is false (base is present).
                let else_label = self.jump_placeholder(raw::COND_JUMP_NOT, is_null);
                // Then-branch (base is Null): out = Null.
                self.code.push(raw::LOAD_NULL);
                self.code.push(out);
                let join_label = self.jump_placeholder(raw::JUMP, 0);
                // Else-branch (base present): out = base.field.
                self.patch_jump(else_label)?;
                self.code.push(raw::GET_FIELD);
                self.code.push(out);
                // Same index space as every other field access (audit C3):
                // `?.` previously hashed the field name with blake3 via
                // method_id_for, reading a slot nothing ever wrote.
                let idx = self.intern_prop_index(&field.name)?;
                self.code.extend_from_slice(&idx.to_le_bytes());
                self.code.push(base_reg);
                self.patch_jump(join_label)?;
                Ok(out)
            }
            other => Err(HandlerCompileError::new(
                format!("unsupported handler operand: {other:?}"),
                expr.span,
            )),
        }
    }
}
