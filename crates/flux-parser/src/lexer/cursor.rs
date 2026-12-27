//! The lexer cursor: mutable state, trivia/newline skipping, and the
//! token-emission + lookahead helpers shared by the scanners.

use super::{Token, TokenKind};

/// The mutable lexer state.
/// The mutable lexer state.
pub(super) struct Lexer<'s> {
    /// Source text being scanned.
    pub(super) src: &'s str,
    /// Byte offsets of every character, parallel to `chars`.
    pub(super) bytes: Vec<usize>,
    /// Characters of the source, in order.
    pub(super) chars: Vec<char>,
    /// Current index into `chars` / `bytes`.
    pub(super) pos: usize,
    /// Open `( [ {` depth; layout tokens are suppressed above zero.
    pub(super) bracket: usize,
    /// Indentation-column stack; element zero is the virtual root (0).
    pub(super) indents: Vec<usize>,
    /// Whether a line boundary at depth zero is pending resolution.
    pub(super) pending_newline: bool,
    /// Whether any token has been emitted yet (suppresses a leading newline).
    pub(super) started: bool,
    /// File id for spans.
    pub(super) file_id: u32,
    /// Emitted tokens.
    pub(super) out: Vec<Token>,
    /// Whether the previously emitted significant token can end a value
    /// (ident, number, string, bool, rparen, rbracket, rbrace). When false,
    /// a `-` begins a negative literal; when true, it is binary minus.
    /// Audit H18: without this, `x = x-1` lexes as `x = x` plus dead `-1`.
    pub(super) prev_can_end_value: bool,
}

impl<'s> Lexer<'s> {
    pub(super) fn new(src: &'s str, file_id: u32) -> Self {
        let bytes: Vec<usize> = src.char_indices().map(|(b, _)| b).collect();
        let chars: Vec<char> = src.chars().collect();
        Self {
            src,
            bytes,
            chars,
            pos: 0,
            bracket: 0,
            indents: vec![0],
            pending_newline: false,
            started: false,
            file_id,
            out: Vec::with_capacity(src.len() / 4 + 8),
            prev_can_end_value: false,
        }
    }

    pub(super) fn is_number(&self, ahead: usize) -> bool {
        self.peek_at(ahead).is_some_and(|c| c.is_ascii_digit())
    }

    pub(super) fn take(&mut self, kind: TokenKind, len: usize) {
        let start = self.cur_byte();
        self.pos += len;
        self.out.push(Token {
            kind,
            start,
            end: self.cur_byte(),
        });
        self.prev_can_end_value = matches!(
            kind,
            TokenKind::Int
                | TokenKind::Float
                | TokenKind::Str
                | TokenKind::Bool
                | TokenKind::Ident
                | TokenKind::RParen
                | TokenKind::RBracket
                | TokenKind::RBrace
        );
    }

    pub(super) fn bracket_tok(&mut self, kind: TokenKind) {
        let start = self.cur_byte();
        let ch = self.peek().expect("char present");
        if ch == '(' || ch == '[' || ch == '{' {
            self.bracket += 1;
        } else {
            self.bracket = self.bracket.saturating_sub(1);
        }
        self.pos += 1;
        self.out.push(Token {
            kind,
            start,
            end: self.cur_byte(),
        });
    }

    pub(super) fn emit(&mut self, kind: TokenKind, start: usize, end: usize) {
        self.out.push(Token { kind, start, end });
    }

    pub(super) fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    pub(super) fn peek_at(&self, ahead: usize) -> Option<char> {
        self.chars.get(self.pos + ahead).copied()
    }

    pub(super) fn cur_byte(&self) -> usize {
        self.bytes.get(self.pos).copied().unwrap_or(self.src.len())
    }

    /// Column (in characters since the previous newline) at `pos`.
    pub(super) fn current_column(&self) -> usize {
        let line_start = self.line_start();
        self.src[line_start..self.cur_byte()].chars().count()
    }

    /// Start byte of the current line (used as a zero-width span anchor).
    pub(super) fn line_start(&self) -> usize {
        self.src[..self.cur_byte()].rfind('\n').map_or(0, |i| i + 1)
    }
}
