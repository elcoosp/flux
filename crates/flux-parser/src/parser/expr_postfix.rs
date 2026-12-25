//! Postfix expressions: call/field/index chains, call arguments,
//! list literals and parenthesized groups. Split out of the former
//! monolithic `parser.rs` (FLUX-088); the bodies are verbatim.

use flux_syntax::Span;

use crate::ast::{Arg, Expr, ExprKind};
use crate::error::ParseError;
use crate::lexer::TokenKind;

use super::Parser;
use super::depth::MAX_PARSE_DEPTH;

impl<'s> Parser<'s> {
    pub(crate) fn postfix_expr(&mut self) -> Result<Expr, ParseError> {
        let mut expr = self.primary()?;
        // Round-11 follow-up: this loop is iterative, but the AST it produces
        // grows one level per postfix operator — so `a.a.a...` × N produces an
        // N-deep `Expr::Field` chain. Two consequences:
        //
        // 1. Each iteration **cloned** the accumulated `expr` (`Box::new(expr
        //    .clone())`), and cloning a `Box<Expr>` recurses one frame per
        //    level, so the clone for a 5 000-deep chain overflowed the parse
        //    thread's stack before the tree was ever complete. Fixed by
        //    `std::mem::replace` — O(1) instead of O(depth).
        // 2. The resulting tree is N-deep, and *dropping* it recurses one
        //    frame per level. Bounding the chain length to `MAX_PARSE_DEPTH`
        //    (512) keeps the drop depth well within any reasonable stack.
        let mut chain_len: usize = 0;
        loop {
            chain_len += 1;
            if chain_len > MAX_PARSE_DEPTH {
                return Err(self.error(
                    self.peek(),
                    "postfix chain too long",
                    Some(format!(
                        "at most {MAX_PARSE_DEPTH} postfix operators (`.`, `?.`, `(`, `{{`) \
                         may be chained on a single expression"
                    )),
                ));
            }
            match self.peek_kind() {
                TokenKind::Dot => {
                    self.eat(TokenKind::Dot)?;
                    let field = self.ident()?;
                    let start = expr.span.start;
                    let base = std::mem::replace(&mut expr, Expr::placeholder());
                    expr = Expr {
                        kind: ExprKind::Field {
                            base: Box::new(base),
                            field,
                        },
                        span: Span::new(self.file_id, start, self.last_end()),
                    };
                }
                TokenKind::QuestionDot => {
                    self.eat(TokenKind::QuestionDot)?;
                    let field = self.ident()?;
                    let start = expr.span.start;
                    let base = std::mem::replace(&mut expr, Expr::placeholder());
                    expr = Expr {
                        kind: ExprKind::OptField {
                            base: Box::new(base),
                            field,
                        },
                        span: Span::new(self.file_id, start, self.last_end()),
                    };
                }
                TokenKind::LParen => {
                    let args = self.call_args()?;
                    let end = self.last_end();
                    let start = expr.span.start;
                    let callee = std::mem::replace(&mut expr, Expr::placeholder());
                    expr = Expr {
                        kind: ExprKind::Call {
                            callee: Box::new(callee),
                            args,
                            trailing: None,
                        },
                        span: Span::new(self.file_id, start, end),
                    };
                }
                TokenKind::LBrace if self.block_postfix => {
                    let block = self.braced_block()?;
                    // A trailing code block makes `f(args) { … }` / `Column { … }`
                    // agree in shape: a `Call` with the block as `trailing`. If the
                    // left-hand side is *already* a `Call` (e.g. `Button(...) { … }`,
                    // where the `(...)` was consumed in the previous loop iteration),
                    // attach the block as that call's `trailing` rather than wrapping
                    // the call in a second, callee-of-callee `Call`.
                    let end = block.span.end;
                    if let ExprKind::Call { trailing, .. } = &mut expr.kind {
                        *trailing = Some(Box::new(block));
                        expr.span = Span::new(self.file_id, expr.span.start, end);
                    } else {
                        let start = expr.span.start;
                        let callee = std::mem::replace(&mut expr, Expr::placeholder());
                        expr = Expr {
                            kind: ExprKind::Call {
                                callee: Box::new(callee),
                                args: Vec::new(),
                                trailing: Some(Box::new(block)),
                            },
                            span: Span::new(self.file_id, start, end),
                        };
                    }
                }
                _ => break,
            }
        }
        Ok(expr)
    }

    fn call_args(&mut self) -> Result<Vec<Arg>, ParseError> {
        self.eat(TokenKind::LParen)?;
        let mut args = Vec::new();
        while !self.at(TokenKind::RParen) {
            args.push(self.arg()?);
            if !self.try_eat(TokenKind::Comma) {
                break;
            }
        }
        self.eat(TokenKind::RParen)?;
        Ok(args)
    }

    pub(crate) fn arg(&mut self) -> Result<Arg, ParseError> {
        let tok = self.peek();
        if tok.kind == TokenKind::Ident && self.peek_at(1) == Some(TokenKind::Colon) {
            let name = self.ident()?;
            self.eat(TokenKind::Colon)?;
            let value = self.expr()?;
            return Ok(Arg::Named { name, value });
        }
        Ok(Arg::Positional(self.expr()?))
    }

    pub(crate) fn list_lit(&mut self) -> Result<Expr, ParseError> {
        let start = self.eat(TokenKind::LBracket)?;
        let mut items = Vec::new();
        while !self.at(TokenKind::RBracket) {
            items.push(self.expr()?);
            if !self.try_eat(TokenKind::Comma) {
                break;
            }
        }
        let end = self.eat(TokenKind::RBracket)?;
        Ok(Expr {
            kind: ExprKind::List(items),
            span: Span::new(self.file_id, start.start as u32, end.end as u32),
        })
    }

    pub(crate) fn paren_expr(&mut self) -> Result<Expr, ParseError> {
        let start = self.eat(TokenKind::LParen)?;
        let inner = self.expr()?;
        let end = self.eat(TokenKind::RParen)?;
        Ok(Expr {
            span: Span::new(self.file_id, start.start as u32, end.end as u32),
            kind: inner.kind,
        })
    }
}
