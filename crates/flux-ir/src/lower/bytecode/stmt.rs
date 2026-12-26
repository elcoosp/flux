//! Handler-body statement lowering: assignments, expression statements,
//! `let` bindings, `if`/`when` dispatch, `match` dispatch, bare calls and the
//! `...` elision marker (Appendix B.3.8).

use flux_parser::{Block, Expr, ExprKind};
use flux_syntax::opcode::raw;

use super::emitter::Emitter;
use super::error::HandlerCompileError;

impl Emitter<'_> {
    /// Emits a bare expression statement (handler body expression).
    pub(super) fn compile_expr_stmt(&mut self, expr: &Expr) -> Result<(), HandlerCompileError> {
        match &expr.kind {
            ExprKind::Assign { target, value } => {
                match &target.kind {
                    ExprKind::Ident(ident) => self.compile_assignment(&ident.name, value),
                    ExprKind::Field { base, field } => {
                        // `record.field = value` — read the record, set the
                        // field at its type-checked positional index, and write
                        // the record back (to its signal or local). FLUX-072 #9.
                        self.compile_field_assignment(base, &field.name, value, target.span)
                    }
                    _ => Err(HandlerCompileError::new(
                        "assignment target must be a signal name or record field".to_owned(),
                        target.span,
                    )),
                }
            }
            ExprKind::Binary { .. } | ExprKind::Int(_) | ExprKind::Ident(_) | ExprKind::Bool(_) => {
                // Side-effect-free expression: evaluate and discard (handlers
                // like `derived` bodies may compute without writing).
                self.compile_value(expr)?;
                Ok(())
            }
            ExprKind::If {
                cond,
                then_block,
                else_branch,
            } => self.compile_if(cond, then_block, else_branch.as_deref()),
            ExprKind::When {
                cond,
                then_block,
                otherwise,
            } => {
                // `when … otherwise` is if/else (the codegen layer renders `when`
                // as `if/else`). Compile identically to `If`, with `otherwise`
                // as the optional else block.
                let else_expr: Option<Expr> = otherwise.as_ref().map(|block| Expr {
                    kind: ExprKind::Lambda {
                        params: Vec::new(),
                        body: block.clone(),
                    },
                    span: block.span,
                });
                self.compile_if(cond, then_block, else_expr.as_ref())
            }
            ExprKind::Match { scrutinee, arms } => self.compile_match(scrutinee, arms),
            // `let x = expr` binds `x` to the compiled value in the local scope.
            // Subsequent `Ident(x)` reads resolve to that register before the
            // signal scope (see `compile_value`).
            ExprKind::Let { pattern, value } => {
                let name = match pattern {
                    flux_parser::LetPattern::Ident(ident) => ident.name.clone(),
                    _ => {
                        return Err(HandlerCompileError::new(
                            "only identifier `let` bindings are supported in handlers".to_owned(),
                            expr.span,
                        ));
                    }
                };
                let reg = match value {
                    Some(v) => self.compile_value(v)?,
                    // A bare `let x` with no initialiser has no value to bind.
                    None => {
                        return Err(HandlerCompileError::new(
                            "a `let` binding in a handler must have an initialiser".to_owned(),
                            expr.span,
                        ));
                    }
                };
                self.locals.insert(name, reg);
                Ok(())
            }
            // A bare call expression as a statement (e.g. `router.navigate(..)`,
            // `refetch()`, `Auth.login(..)`) — emit it for its side effect and
            // discard the result register.
            ExprKind::Call { .. } => {
                self.compile_call(expr)?;
                Ok(())
            }
            // `...` is the spec's elision marker (Appendix B.3.8). A handler body
            // that is deliberately elided compiles to a `NOP` so the lower pass
            // succeeds without inventing behaviour the source omitted.
            ExprKind::Elided => {
                self.code.push(raw::NOP);
                Ok(())
            }
            _ => Err(HandlerCompileError::new(
                "unsupported handler expression".to_owned(),
                expr.span,
            )),
        }
    }

    /// Emits `if`/`when … otherwise` control flow.
    ///
    /// Layout (each jump operand is a relative i32 measured from the *next*
    /// instruction's byte offset, matching the VM decoder's `jump_target`):
    /// ```text
    ///   <cond> -> reg
    ///   COND_JUMP_NOT reg, L_else      ; skip then-branch when false
    ///   <then-branch>
    ///   JUMP L_join                    ; skip else-branch
    /// L_else:
    ///   <else-branch>                  ; absent for `when` with no otherwise
    /// L_join:
    /// ```
    ///
    /// `else_branch` may be a `Block` (a plain `else { … }`), a nested `if`
    /// (`else if …`), or `None` (`when` without `otherwise`). All are compiled
    /// through [`compile_else_expr`], which dispatches on the expression shape.
    pub(super) fn compile_if(
        &mut self,
        cond: &Expr,
        then_block: &Block,
        else_branch: Option<&Expr>,
    ) -> Result<(), HandlerCompileError> {
        let cond_reg = self.compile_value(cond)?;
        let else_label = self.jump_placeholder(raw::COND_JUMP_NOT, cond_reg);
        self.compile_block(then_block)?;
        match else_branch {
            Some(else_branch) => {
                let join_label = self.jump_placeholder(raw::JUMP, 0);
                self.patch_jump(else_label)?;
                self.compile_else_expr(else_branch)?;
                self.patch_jump(join_label)?;
            }
            None => {
                self.patch_jump(else_label)?;
            }
        }
        Ok(())
    }

    /// Compiles an `else`/nested branch expression: a block-shaped body, a nested
    /// `if` (chained `else if`), or a bare statement.
    pub(super) fn compile_else_expr(&mut self, expr: &Expr) -> Result<(), HandlerCompileError> {
        match &expr.kind {
            // `else { … }` lowers to a zero-arg lambda; `when` bodies are real
            // blocks. Unwrap either into its body block.
            ExprKind::Lambda { params, body } if params.is_empty() => self.compile_block(body),
            ExprKind::If { .. } => self.compile_expr_stmt(expr),
            _ => self.compile_block_or_expr(expr),
        }
    }
}
