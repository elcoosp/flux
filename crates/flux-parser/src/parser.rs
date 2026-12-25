//! The Flux recursive-descent parser.
//!
//! Consumes the token stream produced by [`crate::lexer`] and builds the
//! surface [`Ast`] (see [`crate::ast`]). The lexer already resolved
//! indentation into `Indent` / `Dedent` / `Newline` tokens at brace
//! depth zero, so this parser delimits component bodies and view children by
//! layout while keeping `{}` for code blocks, handler bodies and record types.
//!
//! The produced AST is shape-compatible with the previously emitted surface
//! tree, so every downstream consumer (type checker, lowerer, codegen, parity)
//! is unaffected by the syntax change.
//!
//! # Module layout (FLUX-088 split of the former 2466-line `parser.rs`)
//!
//! One single-responsibility module per parse responsibility (mirroring the
//! `vm.rs` / `frame.rs` splits), plus the cursor vocabulary and the entry
//! point, which stay here; this file keeps only the items every submodule
//! shares:
//!
//! - [`depth`] — the bracket pre-scan and recursion ceilings.
//! - [`decl`] / [`decl_data`] — top-level item declarations.
//! - [`block`] — layout-delimited block bodies, view children and state sigils.
//! - [`expr`] / [`expr_postfix`] / [`expr_primary`] — the expression ladder,
//!   postfix/paren/list chains and primary/literal forms.
//! - [`pattern`] — `match`/`let` pattern parsing.
//! - [`control`] — control-flow and lifecycle expressions.
//! - [`types`] — type syntax and identifier tokens.
//! - [`util`] — shared constructor/lexeme helpers.
//! - [`shift`] — sub-parse span relocation.

use crate::ast::{Ast, FnName, Ident, Param, Type, TypeParam};
use crate::error::Location;
use crate::error::ParseError;
use crate::error::line_at;
use crate::lexer::Token;
use crate::lexer::TokenKind;
use crate::lexer::lex;
use flux_syntax::Span;

use depth::check_nesting_depth;
use util::kind_name;

/// Parses `source` into an [`Ast`].
///
/// `file_id` identifies the file in every produced [`Span`]; `path` is the
/// display path used in diagnostics.
///
/// # Errors
///
/// Returns a [`ParseError`] when `source` is not valid Flux, carrying the
/// what/where/why/how diagnostics required by AGENTS.md §3.7.
pub(crate) fn parse_source(source: &str, file_id: u32, path: &str) -> Result<Ast, ParseError> {
    let tokens = lex(source, file_id).map_err(|err| lex_error_to_parse(source, err, path))?;
    if let Some(err) = check_nesting_depth(source, file_id, path) {
        return Err(err);
    }
    let mut parser = Parser {
        tokens: &tokens,
        file_id,
        source,
        path,
        pos: 0,
        block_postfix: true,
        depth: 0,
    };
    parser.parse_program()
}

fn lex_error_to_parse(source: &str, err: crate::lexer::LexError, path: &str) -> ParseError {
    let offset = err.span.start as usize;
    ParseError {
        message: err.message,
        hint: None,
        span: err.span,
        location: Location::from_offset(source, offset),
        path: path.to_owned(),
        line_text: line_at(source, offset),
    }
}

/// The recursive-descent cursor.
struct Parser<'s> {
    /// Token stream (never empty; ends in `Eof`).
    tokens: &'s [Token],
    /// File id for every produced span.
    file_id: u32,
    /// Source text, for span text and diagnostics.
    source: &'s str,
    /// Display path used in diagnostics.
    path: &'s str,
    /// Current index into `tokens`.
    pos: usize,
    /// When `true`, an expression followed by `{` is treated as a `Call` with a
    /// trailing block (e.g. `Column { … }`). Set to `false` while parsing a
    /// `match` scrutinee so the `{` is read as the match body delimiter rather
    /// than a postfix block attached to the scrutinee.
    block_postfix: bool,
    /// Current recursion depth for expression/type/statement parsing.
    /// Guards against stack overflow on maliciously nested input (T-604.2).
    depth: usize,
}

/// The signature tuple returned by [`Parser::fn_sig`].
type FnSig = (FnName, Vec<TypeParam>, Vec<Param>, Option<Type>, u32);
impl<'s> Parser<'s> {
    // ----- token cursor -----------------------------------------------------

    fn peek(&self) -> Token {
        // Return a sentinel `Eof` token (spanning the end of source) when the
        // cursor is past the end, rather than panicking. Callers use `at(Eof)`
        // to terminate loops and `eat`/`expect` to surface a `ParseError`, so a
        // graceful `Eof` keeps arbitrary/malformed input from crashing the
        // parser (required by `parsing_arbitrary_token_soup_never_panics`).
        match self.tokens.get(self.pos) {
            Some(tok) => *tok,
            None => Token {
                kind: TokenKind::Eof,
                start: self.source.len(),
                end: self.source.len(),
            },
        }
    }

    fn peek_kind(&self) -> TokenKind {
        self.peek().kind
    }

    /// The kind of the token after the current one, if any.
    fn next_kind(&self) -> Option<TokenKind> {
        self.tokens.get(self.pos + 1).map(|t| t.kind)
    }

    fn at(&self, kind: TokenKind) -> bool {
        self.peek_kind() == kind
    }

    /// Advances past a token of `kind`, returning it, or errors if it is absent.
    fn eat(&mut self, kind: TokenKind) -> Result<Token, ParseError> {
        if self.at(kind) {
            let tok = self.peek();
            self.pos += 1;
            Ok(tok)
        } else {
            Err(self.expect_error(kind))
        }
    }

    /// Advances past a token of `kind`; returns `false` if it is absent.
    fn try_eat(&mut self, kind: TokenKind) -> bool {
        if self.at(kind) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    /// Advances past any layout `Newline` trivia. The lexer emits `Newline`
    /// tokens between significant lines; block parsers consume them at their
    /// boundaries so indentation (`Indent`/`Dedent`) drives structure.
    fn skip_newlines(&mut self) {
        while self.at(TokenKind::Newline) {
            self.pos += 1;
        }
    }

    /// Advances past any layout trivia: `Newline`, `Indent`, and `Dedent`.
    /// Used at the boundaries of brace-delimited bodies (traits, capabilities,
    /// ADT variant lists) where indentation is significant to the lexer but
    /// irrelevant to these manual loops.
    fn skip_layout(&mut self) {
        while matches!(
            self.peek().kind,
            TokenKind::Newline | TokenKind::Indent | TokenKind::Dedent
        ) {
            self.pos += 1;
        }
    }

    fn span_of(&self, tok: Token) -> Span {
        tok.span(self.file_id)
    }

    fn text_of(&self, tok: Token) -> &'s str {
        &self.source[tok.start..tok.end]
    }

    fn peek_at(&self, ahead: usize) -> Option<TokenKind> {
        self.tokens.get(self.pos + ahead).map(|t| t.kind)
    }

    // ----- diagnostics ------------------------------------------------------

    fn ident_at(&self, tok: Token) -> Ident {
        Ident {
            name: self.text_of(tok).to_owned(),
            span: self.span_of(tok),
        }
    }

    fn error(&self, tok: Token, message: impl Into<String>, hint: Option<String>) -> ParseError {
        let span = self.span_of(tok);
        let offset = span.start as usize;
        ParseError {
            message: message.into(),
            hint,
            span,
            location: Location::from_offset(self.source, offset),
            path: self.path.to_owned(),
            line_text: line_at(self.source, offset),
        }
    }

    fn expect_error(&self, wanted: TokenKind) -> ParseError {
        let tok = self.peek();
        let found = self.text_of(tok).to_owned();
        let where_hint = match wanted {
            TokenKind::Indent => Some("a child line indented past the parent".to_owned()),
            TokenKind::Dedent => Some("a dedented line closing the block".to_owned()),
            TokenKind::LBrace => Some("a `{` opening the block body".to_owned()),
            TokenKind::RParen => Some("a `)` closing the argument list".to_owned()),
            TokenKind::RBrace => Some("add the matching `}` to close this block".to_owned()),
            _ => None,
        };
        self.error(
            tok,
            format!("expected `{}`, found `{}`", kind_name(wanted), found),
            where_hint,
        )
    }

    fn last_end(&self) -> u32 {
        self.tokens[..self.pos]
            .iter()
            .last()
            .map_or(0, |t| t.end as u32)
    }

    // ----- program / declarations ------------------------------------------
}

mod block;
mod control;
mod decl;
mod decl_data;
mod depth;
mod expr;
mod expr_postfix;
mod expr_primary;
mod pattern;
mod shift;
mod types;
mod util;
