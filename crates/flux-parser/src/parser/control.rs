//! Control-flow and lifecycle expressions: `if`/`when`/`match`/
//! `for`/`let`, the unit lifecycle hooks and the resource/await/ref/
//! provide/use-context forms. Split out of the former monolithic `parser.rs`
//! (FLUX-088); the bodies are verbatim.

use flux_syntax::Span;

use crate::ast::{Block, BlockItem, Expr, ExprKind, LifecycleKind};
use crate::error::ParseError;
use crate::lexer::TokenKind;

use super::Parser;

impl<'s> Parser<'s> {
    pub(crate) fn if_expr(&mut self) -> Result<Expr, ParseError> {
        let start = self.eat(TokenKind::If)?;
        let saved = self.block_postfix;
        self.block_postfix = false;
        let cond = self.expr()?;
        self.block_postfix = saved;
        let then_block = self.braced_block()?;
        let mut else_branch = None;
        self.skip_layout();
        if self.try_eat(TokenKind::Else) {
            if self.at(TokenKind::If) {
                // Count each `else if` link against the recursion-depth guard.
                // The chain recurses between `expr()` calls, so `self.depth`
                // never grew along it and a long-enough chain overflowed the
                // stack despite `MAX_PARSE_DEPTH`.
                self.inc_depth(self.peek())?;
                let nested = self.if_expr();
                self.depth -= 1;
                else_branch = Some(Box::new(nested?));
            } else {
                let blk = self.braced_block()?;
                // `else { … }` lowers to a zero-arg lambda so it shares the
                // `If.else_branch` shape (a trailing-block `Call` would not).
                else_branch = Some(Box::new(Expr {
                    kind: ExprKind::Lambda {
                        params: Vec::new(),
                        body: Box::new(blk.clone()),
                    },
                    span: blk.span,
                }));
            }
        }
        Ok(Expr {
            kind: ExprKind::If {
                cond: Box::new(cond),
                then_block: Box::new(then_block),
                else_branch,
            },
            span: Span::new(self.file_id, start.start as u32, self.last_end()),
        })
    }

    pub(crate) fn when_expr(&mut self) -> Result<Expr, ParseError> {
        let start = self.eat(TokenKind::When)?;
        let saved = self.block_postfix;
        self.block_postfix = false;
        let cond = self.expr()?;
        self.block_postfix = saved;
        let then_block = self.braced_block()?;
        let mut otherwise = None;
        self.skip_layout();
        if self.try_eat(TokenKind::Otherwise) {
            otherwise = Some(self.braced_block()?);
        }
        Ok(Expr {
            kind: ExprKind::When {
                cond: Box::new(cond),
                then_block: Box::new(then_block),
                otherwise: otherwise.map(Box::new),
            },
            span: Span::new(self.file_id, start.start as u32, self.last_end()),
        })
    }

    pub(crate) fn match_expr(&mut self) -> Result<Expr, ParseError> {
        let start = self.eat(TokenKind::Match)?;
        let saved = self.block_postfix;
        self.block_postfix = false;
        let scrutinee = self.expr()?;
        self.block_postfix = saved;
        self.eat(TokenKind::LBrace)?;
        let mut arms = Vec::new();
        while !self.at(TokenKind::RBrace) {
            arms.push(self.match_arm()?);
            self.try_eat(TokenKind::Newline);
        }
        let end = self.eat(TokenKind::RBrace)?;
        if arms.is_empty() {
            return Err(self.error(
                end,
                "match must have at least one arm",
                Some("add a `pattern => expression` arm, or remove the empty `match`".to_string()),
            ));
        }
        Ok(Expr {
            kind: ExprKind::Match {
                scrutinee: Box::new(scrutinee),
                arms,
            },
            span: Span::new(self.file_id, start.start as u32, end.end as u32),
        })
    }

    pub(crate) fn for_expr(&mut self) -> Result<Expr, ParseError> {
        let start = self.peek().start as u32;
        self.eat(TokenKind::LParen)?;
        let items = self.expr()?;
        self.try_eat(TokenKind::Comma);
        self.eat(TokenKind::Ident)?; // `key`
        self.eat(TokenKind::Colon)?;
        let key = self.expr()?;
        self.eat(TokenKind::RParen)?;
        let open = self.eat(TokenKind::LBrace)?;
        let binding = self.pattern()?;
        self.eat(TokenKind::FatArrow)?;
        let body_expr = self.expr()?;
        let close = self.eat(TokenKind::RBrace)?;
        let body = Block {
            params: vec![binding],
            items: vec![BlockItem::Expr(body_expr)],
            span: Span::new(self.file_id, open.start as u32, close.end as u32),
        };
        Ok(Expr {
            kind: ExprKind::ForEach {
                items: Box::new(items),
                key: Box::new(key),
                body: Box::new(body),
            },
            span: Span::new(self.file_id, start, close.end as u32),
        })
    }

    pub(crate) fn let_expr(&mut self) -> Result<Expr, ParseError> {
        let start = self.eat(TokenKind::Let)?;
        let pattern = self.let_pattern()?;
        let value = if self.try_eat(TokenKind::Eq) {
            Some(Box::new(self.expr()?))
        } else {
            None
        };
        Ok(Expr {
            kind: ExprKind::Let { pattern, value },
            span: Span::new(self.file_id, start.start as u32, self.last_end()),
        })
    }

    pub(crate) fn unit_lifecycle(&mut self, kind: LifecycleKind) -> Result<Expr, ParseError> {
        let start = self.eat(match kind {
            LifecycleKind::OnMount => TokenKind::OnMount,
            LifecycleKind::OnCleanup => TokenKind::OnCleanup,
            LifecycleKind::Effect => TokenKind::Effect,
            LifecycleKind::Derived => TokenKind::Derived,
            LifecycleKind::Batch => TokenKind::Batch,
            LifecycleKind::Untrack => TokenKind::Untrack,
        })?;
        let body = self.braced_block()?;
        Ok(Expr {
            kind: ExprKind::Lifecycle {
                kind,
                body: Box::new(body.clone()),
            },
            span: Span::new(self.file_id, start.start as u32, body.span.end),
        })
    }

    pub(crate) fn resource_expr(&mut self) -> Result<Expr, ParseError> {
        let start = self.eat(TokenKind::Resource)?;
        self.eat(TokenKind::LParen)?;
        let value = self.expr()?;
        self.eat(TokenKind::RParen)?;
        Ok(Expr {
            kind: ExprKind::Resource(Box::new(value.clone())),
            span: Span::new(self.file_id, start.start as u32, value.span.end),
        })
    }

    pub(crate) fn await_expr(&mut self) -> Result<Expr, ParseError> {
        let start = self.eat(TokenKind::Await)?;
        let value = self.expr()?;
        Ok(Expr {
            kind: ExprKind::Await(Box::new(value.clone())),
            span: Span::new(self.file_id, start.start as u32, value.span.end),
        })
    }

    pub(crate) fn create_ref_expr(&mut self) -> Result<Expr, ParseError> {
        let start = self.eat(TokenKind::CreateRef)?;
        let mut args = Vec::new();
        if self.at(TokenKind::LBracket) {
            args = self.generic_args()?;
        }
        self.eat(TokenKind::LParen)?;
        self.eat(TokenKind::RParen)?;
        Ok(Expr {
            kind: ExprKind::CreateRef { args },
            span: Span::new(self.file_id, start.start as u32, self.last_end()),
        })
    }

    pub(crate) fn provide_expr(&mut self) -> Result<Expr, ParseError> {
        let start = self.eat(TokenKind::Provide)?;
        let context = self.ident()?;
        // The spec (mlp-appendices.md, `provide_expr`) spells the connector
        // `with` (`provide Ctx with value`). `with` is not a reserved keyword,
        // so it lexes as an `Ident`; accept the exact text and keep accepting
        // the legacy `use` spelling so older sources still parse.
        let connector = self.peek();
        let connector_ok = (connector.kind == TokenKind::Ident
            && self.text_of(connector) == "with")
            || connector.kind == TokenKind::Use;
        if !connector_ok {
            return Err(self.error(
                connector,
                "expected `with` after the context name in `provide`",
                Some("write `provide Ctx with value`".to_owned()),
            ));
        }
        self.pos += 1;
        let value = self.expr()?;
        Ok(Expr {
            kind: ExprKind::Provide {
                context,
                value: Box::new(value.clone()),
            },
            span: Span::new(self.file_id, start.start as u32, value.span.end),
        })
    }

    pub(crate) fn use_context_expr(&mut self) -> Result<Expr, ParseError> {
        let start = self.eat(TokenKind::UseContext)?;
        self.eat(TokenKind::LParen)?;
        let context = self.ident()?;
        self.eat(TokenKind::RParen)?;
        Ok(Expr {
            kind: ExprKind::UseContext(context.clone()),
            span: Span::new(self.file_id, start.start as u32, context.span.end),
        })
    }
}
