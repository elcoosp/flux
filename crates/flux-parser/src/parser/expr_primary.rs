//! Primary expressions and literals: the keyword dispatch, string
//! interpolation and lambdas. Split out of the former monolithic `parser.rs`
//! (FLUX-088); the bodies are verbatim.

use flux_syntax::Span;

use crate::ast::{Expr, ExprKind, Ident, LifecycleKind, StrPart};
use crate::error::Location;
use crate::error::ParseError;
use crate::error::line_at;
use crate::lexer::Token;
use crate::lexer::TokenKind;
use crate::lexer::lex;

use super::Parser;
use super::shift::shift_parse_error;
use super::shift::shift_spans;
use super::util::lit;
use super::util::push_escape;

impl<'s> Parser<'s> {
    pub(crate) fn primary(&mut self) -> Result<Expr, ParseError> {
        let tok = self.peek();
        match tok.kind {
            TokenKind::Int => {
                self.pos += 1;
                let v = self
                    .text_of(tok)
                    .parse::<i64>()
                    .map_err(|_| self.error(tok, "integer literal out of 64-bit range", None))?;
                Ok(lit(ExprKind::Int(v), self.span_of(tok)))
            }
            TokenKind::Float => {
                self.pos += 1;
                let v = self
                    .text_of(tok)
                    .parse::<f64>()
                    .map_err(|_| self.error(tok, "float literal is not a valid f64", None))?;
                Ok(lit(ExprKind::Float(v), self.span_of(tok)))
            }
            TokenKind::Bool => {
                self.pos += 1;
                Ok(lit(
                    ExprKind::Bool(self.text_of(tok) == "true"),
                    self.span_of(tok),
                ))
            }
            TokenKind::Str => self.string_lit(tok),
            TokenKind::Ident => {
                let text = self.text_of(tok).to_owned();
                self.pos += 1;
                if let Some(stripped) = text.strip_prefix('$') {
                    Ok(lit(
                        ExprKind::Ident(Ident {
                            name: stripped.to_owned(),
                            span: self.span_of(tok),
                        }),
                        self.span_of(tok),
                    ))
                } else if text == "ForEach" {
                    self.for_expr()
                } else if text == "fn" {
                    // A bare `fn` token in value position is a lambda header.
                    self.lambda()
                } else if text == "Null" {
                    // The `Null` literal (FLUX-053 / ADR-0051) — the absent
                    // value inhabiting every `Option[T]`.
                    Ok(lit(ExprKind::Null, self.span_of(tok)))
                } else {
                    Ok(lit(ExprKind::Ident(self.ident_at(tok)), self.span_of(tok)))
                }
            }
            TokenKind::LParen => self.paren_expr(),
            TokenKind::LBracket => self.list_lit(),
            TokenKind::LBrace => {
                // An anonymous record literal `{ x: 1, y: 2 }` parses as a
                // `Record` value (FLUX-054 / ADR-0052). Only switch to the
                // record path when every entry is `ident: expr` and there is no
                // `name =>` block-param header — otherwise keep the existing
                // code-block / lambda behavior.
                if self.looks_like_record_lit() {
                    let record = self.record_lit()?;
                    return Ok(record);
                }
                let block = self.braced_block()?;
                Ok(Expr {
                    kind: ExprKind::Lambda {
                        params: Vec::new(),
                        body: Box::new(block.clone()),
                    },
                    span: block.span,
                })
            }
            TokenKind::Fn => self.lambda(),
            TokenKind::If => self.if_expr(),
            TokenKind::When => self.when_expr(),
            TokenKind::Match => self.match_expr(),
            TokenKind::Ellipsis => {
                self.pos += 1;
                Ok(lit(ExprKind::Elided, self.span_of(tok)))
            }
            TokenKind::Pipe | TokenKind::Or => self.lambda(),
            TokenKind::OnMount => self.unit_lifecycle(LifecycleKind::OnMount),
            TokenKind::OnCleanup => self.unit_lifecycle(LifecycleKind::OnCleanup),
            TokenKind::Effect => self.unit_lifecycle(LifecycleKind::Effect),
            TokenKind::Derived => self.unit_lifecycle(LifecycleKind::Derived),
            TokenKind::Batch => self.unit_lifecycle(LifecycleKind::Batch),
            TokenKind::Untrack => self.unit_lifecycle(LifecycleKind::Untrack),
            TokenKind::Resource => self.resource_expr(),
            TokenKind::Await => self.await_expr(),
            TokenKind::CreateRef => self.create_ref_expr(),
            TokenKind::Provide => self.provide_expr(),
            TokenKind::UseContext => self.use_context_expr(),
            TokenKind::Let => self.let_expr(),
            _ => Err(self.error(
                tok,
                format!("expected an expression, found `{}`", self.text_of(tok)),
                None,
            )),
        }
    }

    fn string_lit(&mut self, tok: Token) -> Result<Expr, ParseError> {
        self.pos += 1;
        let raw = self.text_of(tok);
        let inner_start = tok.start + 1; // just past the opening quote
        let inner = &raw[1..raw.len().saturating_sub(1)];
        let mut parts = Vec::new();
        let mut text = String::new();
        let mut scan = 0usize; // byte offset into `inner`
        while scan < inner.len() {
            // `scan < inner.len()` is the loop invariant, so the remainder is
            // never empty; let-else keeps §2.1's no-expect rule.
            let Some(ch) = inner[scan..].chars().next() else {
                break;
            };
            let ch_len = ch.len_utf8();
            if ch == '\\' {
                let next = inner[scan + ch_len..].chars().next();
                if let Some(next) = next {
                    push_escape(&mut text, next);
                }
                scan += ch_len + next.map_or(0, char::len_utf8);
            } else if ch == '{' {
                if !text.is_empty() {
                    parts.push(StrPart::Text(std::mem::take(&mut text)));
                }
                // Absolute source offset of the `{` we just saw.
                let open = inner_start + scan;
                let (interp, consumed) = self.interp_expr(open)?;
                parts.push(StrPart::Interp(interp));
                scan += consumed;
            } else {
                text.push(ch);
                scan += ch_len;
            }
        }
        if !text.is_empty() {
            parts.push(StrPart::Text(text));
        }
        Ok(lit(ExprKind::Str(parts), self.span_of(tok)))
    }

    /// Parses the expression inside a `{ … }` string interpolation. `open` is
    /// the absolute byte offset of the opening `{` in `self.source`. We locate
    /// the matching `}`, re-lex that slice and parse it as a bare expression,
    /// then shift its spans so they stay relative to the whole source (matching
    /// every other node in the tree).
    fn interp_expr(&mut self, open: usize) -> Result<(Expr, usize), ParseError> {
        let mut depth = 1usize;
        let mut idx = open + 1;
        let bytes = self.source.as_bytes();
        while idx < self.source.len() {
            match bytes[idx] {
                b'{' => depth += 1,
                b'}' => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                b'"' => {
                    // Skip string contents; interpolations nest braces but a
                    // `}` inside a string belongs to the string, not the interp.
                    idx += 1;
                    while idx < self.source.len() {
                        match bytes[idx] {
                            b'\\' => idx += 1,
                            b'"' => break,
                            _ => {}
                        }
                        idx += 1;
                    }
                }
                _ => {}
            }
            idx += 1;
        }
        if idx >= self.source.len() {
            return Err(ParseError {
                message: "unterminated string interpolation: no closing `}`".to_owned(),
                hint: Some("add the `}` that closes this `{…}` interpolation".to_owned()),
                span: Span::new(self.file_id, open as u32, (open + 1) as u32),
                location: Location::from_offset(self.source, open),
                path: self.path.to_owned(),
                line_text: line_at(self.source, open),
            });
        }
        // The interpolated expression is the slice between the braces.
        let inner = &self.source[open + 1..idx];
        let tokens = lex(inner, self.file_id).map_err(|err| {
            let off = (open + 1) as u32;
            ParseError {
                message: err.message,
                hint: None,
                span: Span::new(self.file_id, err.span.start + off, err.span.end + off),
                location: Location::from_offset(self.source, open + 1 + err.span.start as usize),
                path: self.path.to_owned(),
                line_text: line_at(self.source, open + 1),
            }
        })?;
        let mut sub = Parser {
            tokens: &tokens,
            file_id: self.file_id,
            source: inner,
            path: self.path,
            pos: 0,
            block_postfix: true,
            // Inherit the outer parser's recursion depth (+1 for this nesting
            // level). Each nested string interpolation creates a fresh
            // sub-parser; starting it back at 0 let `{ "{ "{ … }" }" }`
            // recurse unbounded past `MAX_PARSE_DEPTH` and overflow the stack.
            depth: self.depth + 1,
        };
        let expr = sub
            .expr()
            .map_err(|err| shift_parse_error(err, open as u32 + 1, self.source))?;
        // Advance past the closing `}` for the caller.
        self.pos = self
            .tokens
            .iter()
            .position(|t| t.start > idx)
            .unwrap_or(self.tokens.len());
        // `idx` is the index of the closing `}`; report the byte span consumed
        // (including both braces) so the caller can skip past the whole
        // interpolation instead of re-scanning its contents as literal text.
        Ok((shift_spans(expr, open as u32 + 1), idx - open + 1))
    }

    fn lambda(&mut self) -> Result<Expr, ParseError> {
        let start = self.peek().start;
        let mut params = Vec::new();
        match self.peek_kind() {
            TokenKind::Or => {
                self.eat(TokenKind::Or)?;
                if self.at(TokenKind::Or) {
                    self.eat(TokenKind::Or)?; // `||` parameterless
                }
            }
            TokenKind::Pipe => {
                self.eat(TokenKind::Pipe)?;
                loop {
                    params.push(self.param()?);
                    if self.try_eat(TokenKind::Comma) {
                        continue;
                    }
                    break;
                }
                self.eat(TokenKind::Pipe)?;
            }
            TokenKind::Fn => {
                self.eat(TokenKind::Fn)?;
                if self.at(TokenKind::LParen) {
                    self.eat(TokenKind::LParen)?;
                    while !self.at(TokenKind::RParen) {
                        params.push(self.param()?);
                        if !self.try_eat(TokenKind::Comma) {
                            break;
                        }
                    }
                    self.eat(TokenKind::RParen)?;
                }
            }
            _ => {}
        }
        let body = self.braced_block()?;
        Ok(Expr {
            kind: ExprKind::Lambda {
                params,
                body: Box::new(body.clone()),
            },
            span: Span::new(self.file_id, start as u32, body.span.end),
        })
    }
}
