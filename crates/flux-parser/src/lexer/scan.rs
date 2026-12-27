//! The token scanners: the driver loop and per-literal productions
//! (state sigils, strings, numbers, identifiers).

use flux_syntax::Span;

use super::cursor::Lexer;
use super::{LexError, Token, TokenKind, keyword_kind};

impl<'s> Lexer<'s> {
    pub(super) fn run(mut self) -> Result<Vec<Token>, LexError> {
        while self.pos < self.chars.len() {
            self.skip_trivia()?;
            if self.pos >= self.chars.len() {
                break;
            }
            // Resolve a pending line boundary before a significant token,
            // unless this is the very first token of the file.
            if self.pending_newline {
                if self.started {
                    self.resolve_newline()?;
                }
                self.pending_newline = false;
            }
            self.started = true;
            self.next_token()?;
        }
        // Close any open layout levels at end of file.
        while self.indents.len() > 1 {
            self.indents.pop();
            self.emit(TokenKind::Dedent, self.src.len(), self.src.len());
        }
        self.emit(TokenKind::Eof, self.src.len(), self.src.len());
        Ok(self.out)
    }

    /// Skips spaces, tabs, comments and (at depth zero) blank lines.
    fn skip_trivia(&mut self) -> Result<(), LexError> {
        loop {
            match self.peek() {
                Some(' ') | Some('\t') | Some('\r') => self.pos += 1,
                Some('/') if self.peek_at(1) == Some('/') => {
                    // Skip to end of line but do NOT consume the '\n' itself:
                    // the `Some('\n')` arm below must observe it so that a
                    // pending line boundary (and thus Indent/Dedent layout)
                    // is still emitted for the next significant token.
                    // Trailing comments after code used to swallow the
                    // newline, losing the following line's layout entirely.
                    while let Some(ch) = self.peek() {
                        if ch == '\n' {
                            break;
                        }
                        self.pos += 1;
                    }
                }
                Some('\n') => {
                    self.pos += 1;
                    if self.bracket == 0 {
                        self.pending_newline = true;
                    }
                }
                _ => break,
            }
        }
        Ok(())
    }

    /// Emits Indent / Dedent / Newline based on `column` of the next token.
    fn resolve_newline(&mut self) -> Result<(), LexError> {
        let col_start = self.line_start();
        let indent = self.current_column();
        let top = *self.indents.last().expect("indent stack non-empty");
        if indent > top {
            self.indents.push(indent);
            self.emit(TokenKind::Newline, col_start, col_start);
            self.emit(TokenKind::Indent, col_start, col_start);
        } else if indent == top {
            self.emit(TokenKind::Newline, col_start, col_start);
        } else {
            while *self.indents.last().expect("indent stack non-empty") > indent {
                self.indents.pop();
                self.emit(TokenKind::Dedent, col_start, col_start);
            }
            if *self.indents.last().expect("indent stack non-empty") != indent {
                return Err(LexError::new(
                    "inconsistent indentation: this line is indented to a level \
                     that matches no enclosing block",
                    Span::new(self.file_id, col_start as u32, col_start as u32 + 1),
                ));
            }
            self.emit(TokenKind::Newline, col_start, col_start);
        }
        Ok(())
    }

    pub(super) fn next_token(&mut self) -> Result<(), LexError> {
        let start = self.cur_byte();
        let ch = self.peek().expect("caller guarantees a char");
        match ch {
            '$' => self.lex_state_sigil(start),
            ':' => self.take(TokenKind::Colon, 1),
            ',' => self.take(TokenKind::Comma, 1),
            '.' if self.peek_at(1) == Some('.') && self.peek_at(2) == Some('.') => {
                self.take(TokenKind::Ellipsis, 3)
            }
            '.' if self.peek_at(1) == Some('?') => self.take(TokenKind::QuestionDot, 2),
            '.' => self.take(TokenKind::Dot, 1),
            '?' if self.peek_at(1) == Some('.') => self.take(TokenKind::QuestionDot, 2),
            '=' if self.peek_at(1) == Some('>') => self.take(TokenKind::FatArrow, 2),
            '=' if self.peek_at(1) == Some('=') => self.take(TokenKind::EqEq, 2),
            '=' => self.take(TokenKind::Eq, 1),
            '!' if self.peek_at(1) == Some('=') => self.take(TokenKind::NotEq, 2),
            '!' => self.take(TokenKind::Not, 1),
            '<' if self.peek_at(1) == Some('=') => self.take(TokenKind::LtEq, 2),
            '<' => self.take(TokenKind::Lt, 1),
            '>' if self.peek_at(1) == Some('=') => self.take(TokenKind::GtEq, 2),
            '>' => self.take(TokenKind::Gt, 1),
            '-' if self.peek_at(1) == Some('>') => self.take(TokenKind::Arrow, 2),
            '-' if !self.prev_can_end_value && self.is_number(1) => self.lex_number(start),
            '-' => self.take(TokenKind::Minus, 1),
            '@' => self.take(TokenKind::At, 1),
            '(' => self.bracket_tok(TokenKind::LParen),
            ')' => self.bracket_tok(TokenKind::RParen),
            '{' => self.bracket_tok(TokenKind::LBrace),
            '}' => self.bracket_tok(TokenKind::RBrace),
            '[' => self.bracket_tok(TokenKind::LBracket),
            ']' => self.bracket_tok(TokenKind::RBracket),
            '+' => self.take(TokenKind::Plus, 1),
            '*' => self.take(TokenKind::Star, 1),
            '/' => self.take(TokenKind::Slash, 1),
            '%' => self.take(TokenKind::Percent, 1),
            '&' if self.peek_at(1) == Some('&') => self.take(TokenKind::And, 2),
            '|' if self.peek_at(1) == Some('|') => self.take(TokenKind::Or, 2),
            '|' => self.take(TokenKind::Pipe, 1),
            '"' => self.lex_string(start)?,
            '0'..='9' => self.lex_number(start),
            c if c.is_ascii_alphabetic() || c == '_' => self.lex_ident(start),
            other => {
                return Err(LexError::new(
                    format!("unexpected character `{other}`"),
                    Span::new(
                        self.file_id,
                        start as u32,
                        (start + other.len_utf8()) as u32,
                    ),
                ));
            }
        }
        Ok(())
    }

    /// Lexes a `$name` state sigil as a single `Ident` token so the parser can
    /// recognise state declarations uniformly with bare-name references.
    pub(super) fn lex_state_sigil(&mut self, start: usize) {
        self.pos += 1; // consume '$'
        while let Some(ch) = self.peek() {
            if ch.is_ascii_alphanumeric() || ch == '_' {
                self.pos += 1;
            } else {
                break;
            }
        }
        self.out.push(Token {
            kind: TokenKind::Ident,
            start,
            end: self.cur_byte(),
        });
        self.prev_can_end_value = true;
    }

    pub(super) fn lex_string(&mut self, start: usize) -> Result<(), LexError> {
        self.pos += 1; // opening quote
        let mut depth = 0usize;
        loop {
            match self.peek() {
                None => {
                    return Err(LexError::new(
                        "unterminated string literal",
                        Span::new(self.file_id, start as u32, self.src.len() as u32),
                    ));
                }
                Some('\n') => {
                    return Err(LexError::new(
                        "unterminated string literal",
                        Span::new(self.file_id, start as u32, self.cur_byte() as u32),
                    ));
                }
                Some('\\') => {
                    self.pos += 2;
                }
                Some('{') => {
                    depth += 1;
                    self.pos += 1;
                }
                Some('}') => {
                    depth = depth.saturating_sub(1);
                    self.pos += 1;
                }
                Some('"') if depth == 0 => {
                    self.pos += 1;
                    break;
                }
                Some(_) => self.pos += 1,
            }
        }
        self.out.push(Token {
            kind: TokenKind::Str,
            start,
            end: self.cur_byte(),
        });
        self.prev_can_end_value = true;
        Ok(())
    }

    pub(super) fn lex_number(&mut self, start: usize) {
        if self.peek() == Some('-') {
            self.pos += 1;
        }
        while let Some(ch) = self.peek() {
            if ch.is_ascii_digit() {
                self.pos += 1;
            } else {
                break;
            }
        }
        let is_float =
            self.peek() == Some('.') && self.peek_at(1).is_some_and(|c| c.is_ascii_digit());
        if is_float {
            self.pos += 1; // '.'
            while let Some(ch) = self.peek() {
                if ch.is_ascii_digit() {
                    self.pos += 1;
                } else {
                    break;
                }
            }
            self.out.push(Token {
                kind: TokenKind::Float,
                start,
                end: self.cur_byte(),
            });
        } else {
            self.out.push(Token {
                kind: TokenKind::Int,
                start,
                end: self.cur_byte(),
            });
        }
        self.prev_can_end_value = true;
    }

    pub(super) fn lex_ident(&mut self, start: usize) {
        while let Some(ch) = self.peek() {
            if ch.is_ascii_alphanumeric() || ch == '_' {
                self.pos += 1;
            } else {
                break;
            }
        }
        let text = &self.src[start..self.cur_byte()];
        let kind = keyword_kind(text).unwrap_or(TokenKind::Ident);
        self.out.push(Token {
            kind,
            start,
            end: self.cur_byte(),
        });
        // Whether this token can end a value: Ident (including bare
        // names like `x`) and Bool (true/false) can; keywords like
        // Let/If/Fn cannot.
        self.prev_can_end_value = matches!(kind, TokenKind::Ident | TokenKind::Bool);
    }
}
