//! Block bodies and view children: layout-delimited blocks, record
//! literals, block params and the `state`/`derived` sigils, plus the shared
//! recursion-depth bump. Split out of the former monolithic `parser.rs`
//! (FLUX-088); the bodies are verbatim.

use flux_syntax::Span;

use crate::ast::{Arg, Block, BlockItem, DerivedDecl, Expr, ExprKind, Ident, Pattern, StateDecl};
use crate::error::ParseError;
use crate::lexer::Token;
use crate::lexer::TokenKind;

use super::Parser;
use super::depth::MAX_PARSE_DEPTH;

impl<'s> Parser<'s> {
    /// Parses an indentation-delimited block: the current line already carries
    /// an `Indent`; items follow until the matching `Dedent`.
    pub(crate) fn indented_block(&mut self) -> Result<Block, ParseError> {
        let start = self.peek().start;
        self.skip_newlines();
        if !self.at(TokenKind::Indent) {
            // `compo A` with no indented children: an empty body.
            return Ok(Block {
                params: Vec::new(),
                items: Vec::new(),
                span: Span::new(self.file_id, start as u32, start as u32),
            });
        }
        let start = self.eat(TokenKind::Indent)?;
        let mut items = Vec::new();
        while !self.at(TokenKind::Dedent) && !self.at(TokenKind::Eof) {
            self.skip_newlines();
            if self.at(TokenKind::Dedent) || self.at(TokenKind::Eof) {
                break;
            }
            items.push(self.block_item()?);
            self.try_eat(TokenKind::Newline);
        }
        let end = self
            .eat(TokenKind::Dedent)
            .map(|t| t.end)
            .unwrap_or(start.end);
        Ok(Block {
            params: Vec::new(),
            items,
            span: Span::new(self.file_id, start.start as u32, end as u32),
        })
    }

    /// Parses a braced code block: `{ ... }`.
    pub(crate) fn braced_block(&mut self) -> Result<Block, ParseError> {
        let start = self.eat(TokenKind::LBrace)?;
        self.skip_newlines();
        let mut params = Vec::new();
        if self.is_block_param_list() {
            params = self.parse_block_params()?;
        }
        let is_prop_block = self.at(TokenKind::Ident) && self.next_kind() == Some(TokenKind::Colon);
        let mut items = Vec::new();
        while !self.at(TokenKind::RBrace) && !self.at(TokenKind::Eof) {
            self.skip_layout();
            if self.at(TokenKind::RBrace) || self.at(TokenKind::Eof) {
                break;
            }
            if is_prop_block {
                let name = self.ident()?;
                self.eat(TokenKind::Colon)?;
                let value = self.expr()?;
                items.push(BlockItem::Prop { name, value });
            } else {
                items.push(self.block_item()?);
            }
            self.try_eat(TokenKind::Newline);
            self.try_eat(TokenKind::Comma); // optional separators
        }
        let end = self.eat(TokenKind::RBrace)?;
        Ok(Block {
            params,
            items,
            span: Span::new(self.file_id, start.start as u32, end.end as u32),
        })
    }

    /// Whether the `{ ... }` at the cursor is an anonymous record literal
    /// (`{ x: 1, y: 2 }`) rather than a code block. True only when there is no
    /// `name =>` block-param header and every top-level entry is `ident: expr`.
    pub(crate) fn looks_like_record_lit(&self) -> bool {
        if self.is_block_param_list() {
            return false;
        }
        // Inspect the first entry: it must be `ident:`.
        let first = self.tokens.get(self.pos + 1);
        match first {
            Some(t) if t.kind == TokenKind::Ident => {
                self.tokens.get(self.pos + 2).map(|t| t.kind) == Some(TokenKind::Colon)
            }
            _ => false,
        }
    }

    /// Parses an anonymous record literal `{ name: expr, ... }` (FLUX-054).
    /// The record carries no type name; the checker treats it as a structural
    /// `TcType::Record`.
    pub(crate) fn record_lit(&mut self) -> Result<Expr, ParseError> {
        let start = self.eat(TokenKind::LBrace)?;
        self.skip_newlines();
        let mut fields = Vec::new();
        while !self.at(TokenKind::RBrace) && !self.at(TokenKind::Eof) {
            self.skip_layout();
            if self.at(TokenKind::RBrace) || self.at(TokenKind::Eof) {
                break;
            }
            let name = self.ident()?;
            self.eat(TokenKind::Colon)?;
            let value = self.expr()?;
            fields.push((name, value));
            self.try_eat(TokenKind::Newline);
            self.try_eat(TokenKind::Comma);
        }
        let end = self.eat(TokenKind::RBrace)?;
        let span = Span::new(self.file_id, start.start as u32, end.end as u32);
        // Anonymous records have no type name; use an empty identifier so the
        // checker's `ExprKind::Record` arm produces a structural record.
        let name = Ident {
            name: String::new(),
            span,
        };
        Ok(Expr {
            kind: ExprKind::Record { name, fields },
            span,
        })
    }

    /// Whether the tokens after `{` form a `name (, name)* =>` header.
    fn is_block_param_list(&self) -> bool {
        let mut p = self.pos + 1;
        loop {
            match self.tokens.get(p).map(|t| t.kind) {
                Some(TokenKind::Ident) => p += 1,
                Some(TokenKind::Comma) => p += 1,
                Some(TokenKind::FatArrow) => return true,
                _ => return false,
            }
        }
    }

    fn parse_block_params(&mut self) -> Result<Vec<Pattern>, ParseError> {
        let mut params = Vec::new();
        loop {
            let id = self.ident()?;
            params.push(Pattern::Ident(id));
            if self.try_eat(TokenKind::Comma) {
                continue;
            }
            break;
        }
        self.eat(TokenKind::FatArrow)?;
        Ok(params)
    }

    fn block_item(&mut self) -> Result<BlockItem, ParseError> {
        let tok = self.peek();
        if tok.kind == TokenKind::State || self.is_state_sigil(tok) {
            return self.state_decl();
        }
        if tok.kind == TokenKind::Derived {
            return self.derived_decl();
        }
        let expr = self.expr()?;
        // A view call in the dream syntax reads `Name key: value, key: value`
        // (spaced props, no parentheses) and may own an indented child block.
        // We recognise it here so a trailing `:` prop list is collected into
        // named call arguments rather than a bare `BlockItem::Prop`.
        if matches!(expr.kind, ExprKind::Ident(_)) {
            let mut args = Vec::new();
            // A dream view call reads `Callee prop: value, prop: value` where
            // each property name is an identifier immediately followed by a
            // colon. We collect those into named call arguments.
            while self.at(TokenKind::Ident) && self.next_kind() == Some(TokenKind::Colon) {
                let name = self.ident()?;
                self.eat(TokenKind::Colon)?;
                let value = self.expr()?;
                args.push(Arg::Named { name, value });
                self.try_eat(TokenKind::Comma);
            }
            if !args.is_empty() {
                self.skip_newlines();
                let trailing = if self.at(TokenKind::Indent) {
                    Some(Box::new(self.indented_block()?))
                } else {
                    None
                };
                return Ok(BlockItem::Expr(Expr {
                    kind: ExprKind::Call {
                        callee: Box::new(expr.clone()),
                        args,
                        trailing,
                    },
                    span: Span::new(self.file_id, expr.span.start, self.last_end()),
                }));
            }
        }
        Ok(BlockItem::Expr(expr))
    }

    fn is_state_sigil(&self, tok: Token) -> bool {
        self.text_of(tok).starts_with('$')
    }

    fn state_decl(&mut self) -> Result<BlockItem, ParseError> {
        let sigil = self.peek();
        let start = sigil.start;
        let name_text = self.text_of(sigil);
        let name = if let Some(stripped) = name_text.strip_prefix('$') {
            self.pos += 1;
            Ident {
                name: stripped.to_owned(),
                span: Span::new(self.file_id, (start + 1) as u32, sigil.end as u32),
            }
        } else {
            self.pos += 1; // consume `state`
            self.ident()?
        };
        let mut ty = None;
        if self.try_eat(TokenKind::Colon) {
            ty = Some(self.ty()?);
        }
        self.eat(TokenKind::Eq)?;
        let init = self.expr()?;
        Ok(BlockItem::State(StateDecl {
            name,
            ty,
            init: init.clone(),
            span: Span::new(self.file_id, start as u32, init.span.end),
        }))
    }

    /// Parses `derived name = expr` — a computed signal that re-derives from
    /// its sources. Mirrors [`Self::state_decl`] but produces a
    /// [`BlockItem::Derived`] (FLUX-072 #12).
    fn derived_decl(&mut self) -> Result<BlockItem, ParseError> {
        let start = self.eat(TokenKind::Derived)?;
        let name = self.ident()?;
        let mut ty = None;
        if self.try_eat(TokenKind::Colon) {
            ty = Some(self.ty()?);
        }
        self.eat(TokenKind::Eq)?;
        let init = self.expr()?;
        Ok(BlockItem::Derived(DerivedDecl {
            name,
            ty,
            init: init.clone(),
            span: Span::new(self.file_id, start.start as u32, init.span.end),
        }))
    }

    // ----- expressions ------------------------------------------------------

    /// Increments the recursion-depth counter, returning an error past
    /// [`MAX_PARSE_DEPTH`] so deeply-nested input cannot overflow the stack.
    pub(crate) fn inc_depth(&mut self, tok: Token) -> Result<(), ParseError> {
        if self.depth >= MAX_PARSE_DEPTH {
            Err(self.error(tok, "expression nesting too deep", None))
        } else {
            self.depth += 1;
            Ok(())
        }
    }
}
