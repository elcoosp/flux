//! The Flux lexical analyzer.
//!
//! The lexer performs a single left-to-right pass over the source, producing a
//! flat `Vec<Token>` with byte spans. It is allocation-free per token: tokens
//! carry byte ranges into the source, and the parser slices the text it needs.
//!
//! Two features make it suitable for the indentation-delimited surface syntax
//! (Appendix B as revised by the FLUX-00X syntax ADR):
//!
//! * **INDENT / DEDENT layout tokens.** At brace depth zero, line boundaries
//!   carry layout meaning. The lexer compares the indentation of the next
//!   significant line against a stack of open indent levels and emits `Indent`,
//!   `Dedent` or `Newline` so the parser can delimit component bodies and view
//!   children without braces. Inside `( [ {` the newline is ordinary whitespace
//!   and emits nothing.
//! * **`||` vs `|`.** A doubled pipe is the boolean-or operator *and* the
//!   parameterless-lambda marker; a single pipe is the lambda/branch marker.
//!   The parser disambiguates by position, so the lexer keeps them distinct.
//!
//! A 500-line file lexes in well under the 5 ms parse budget (Appendix C §3.6).

use flux_syntax::Span;

/// A lexical token kind.
///
/// The discriminant values are stable for the lifetime of the surface grammar;
/// downstream consumers (the `flux-lsp` semantic-tokens provider) match on the
/// variant, not the numeric value. Layout tokens (`Indent`/`Dedent`/`Newline`)
/// carry no highlights of their own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokenKind {
    /// Layout: indentation increased relative to the enclosing level.
    Indent,
    /// Layout: indentation decreased; closes one or more blocks.
    Dedent,
    /// Layout: a line boundary at the same indent as the enclosing block.
    Newline,

    /// An integer literal (may carry a leading `-`).
    Int,
    /// A floating-point literal.
    Float,
    /// A string literal, including `{interp}` segments.
    Str,
    /// A boolean literal `true` / `false`.
    Bool,

    /// An identifier (not a keyword), or a `$name` state sigil.
    Ident,

    /// `compo` / `component` — a component declaration.
    Compo,
    /// `fn` — a function or lambda header.
    Fn,
    /// `let` — a binding.
    Let,
    /// `if`.
    If,
    /// `else`.
    Else,
    /// `when`.
    When,
    /// `otherwise`.
    Otherwise,
    /// `match`.
    Match,
    /// `use`.
    Use,
    /// `type`.
    Type,
    /// `record` — a product-type (struct) declaration.
    Record,
    /// `trait`.
    Trait,
    /// `capability`.
    Capability,
    /// `state` — the legacy state keyword (the `$` sigil is preferred).
    State,
    /// `derived`.
    Derived,
    /// `effect`.
    Effect,
    /// `onMount`.
    OnMount,
    /// `onCleanup`.
    OnCleanup,
    /// `batch`.
    Batch,
    /// `untrack`.
    Untrack,
    /// `resource`.
    Resource,
    /// `async` — the `async fn` method marker in `trait`/`capability` blocks.
    Async,
    /// `await`.
    Await,
    /// `createRef`.
    CreateRef,
    /// `provide`.
    Provide,
    /// `useContext`.
    UseContext,

    /// `:` — a prop/field separator.
    Colon,
    /// `,` — argument / entry separator.
    Comma,
    /// `=` — assignment, not `==`.
    Eq,
    /// `==` — equality comparison.
    EqEq,
    /// `!=` — inequality comparison.
    NotEq,
    /// `!` — boolean negation prefix (desugared to `!= true` by the parser).
    Not,
    /// `<` — less-than.
    Lt,
    /// `>` — greater-than.
    Gt,
    /// `<=` — less-than-or-equal.
    LtEq,
    /// `>=` — greater-than-or-equal.
    GtEq,
    /// `=>` — a branch or closure-parameter arrow.
    FatArrow,
    /// `.` — a field or member access.
    Dot,
    /// `?.` — optional (null-safe) member access (FLUX-053 / ADR-0051).
    QuestionDot,
    /// `->` — a function return-type arrow.
    Arrow,
    /// `@` — an annotation marker.
    At,
    /// `(` — open parenthesis.
    LParen,
    /// `)` — close parenthesis.
    RParen,
    /// `{` — open brace.
    LBrace,
    /// `}` — close brace.
    RBrace,
    /// `[` — open bracket.
    LBracket,
    /// `]` — close bracket.
    RBracket,
    /// `+` — addition.
    Plus,
    /// `-` — subtraction (binary) or the sign of a number literal.
    Minus,
    /// `*` — multiplication.
    Star,
    /// `/` — division.
    Slash,
    /// `%` — remainder.
    Percent,
    /// `&` — boolean and.
    And,
    /// `|` — lambda/branch marker.
    Pipe,
    /// `||` — boolean-or *and* parameterless-lambda marker.
    Or,
    /// `...` — an elided body marker.
    Ellipsis,

    /// End of input.
    Eof,
}

/// One lexical token: its kind and the byte span it covers in the source.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Token {
    /// Token classification.
    pub kind: TokenKind,
    /// Inclusive-start byte offset.
    pub start: usize,
    /// Exclusive-end byte offset.
    pub end: usize,
}

impl Token {
    /// Builds a span for this token in `file_id`.
    #[must_use]
    pub(crate) fn span(self, file_id: u32) -> Span {
        Span::new(file_id, self.start as u32, self.end as u32)
    }
}

/// A lexical error with a byte span for diagnostics.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LexError {
    /// Human-readable description.
    pub(crate) message: String,
    /// Byte span of the offending text.
    pub(crate) span: Span,
}

impl LexError {
    fn new(message: impl Into<String>, span: Span) -> Self {
        Self {
            message: message.into(),
            span,
        }
    }
}

/// Maps an identifier's text to its keyword kind, if it is a keyword.
///
/// Returns `None` for identifiers and the `$name` state sigil.
#[must_use]
pub fn keyword_kind(text: &str) -> Option<TokenKind> {
    Some(match text {
        "compo" | "component" => TokenKind::Compo,
        "fn" => TokenKind::Fn,
        "let" => TokenKind::Let,
        "if" => TokenKind::If,
        "else" => TokenKind::Else,
        "when" => TokenKind::When,
        "otherwise" => TokenKind::Otherwise,
        "match" => TokenKind::Match,
        "use" => TokenKind::Use,
        "type" => TokenKind::Type,
        "record" => TokenKind::Record,
        "trait" => TokenKind::Trait,
        "capability" => TokenKind::Capability,
        "state" => TokenKind::State,
        "derived" => TokenKind::Derived,
        "effect" => TokenKind::Effect,
        "onMount" => TokenKind::OnMount,
        "onCleanup" => TokenKind::OnCleanup,
        "batch" => TokenKind::Batch,
        "untrack" => TokenKind::Untrack,
        "resource" => TokenKind::Resource,
        "async" => TokenKind::Async,
        "await" => TokenKind::Await,
        "createRef" => TokenKind::CreateRef,
        "provide" => TokenKind::Provide,
        "useContext" => TokenKind::UseContext,
        "true" | "false" => TokenKind::Bool,
        _ => return None,
    })
}

/// Lexes `source` into tokens, resolving indentation into layout tokens.
///
/// The returned tokens carry byte spans; callers that only need highlighting
/// (e.g. the `flux-lsp` semantic-tokens provider) can iterate `(kind, start,
/// end)` without involving the parser. A `LexError` is returned for an
/// unterminated string literal or a dedent that matches no enclosing indent.
///
/// # Errors
///
/// Returns a [`LexError`] for an unterminated string literal or a dedent that
/// matches no enclosing indent level.
pub fn lex(source: &str, file_id: u32) -> Result<Vec<Token>, LexError> {
    let lexer = Lexer::new(source, file_id);
    lexer.run()
}

/// Lexes `source` for a highlight-only consumer, using synthetic `file_id` `0`.
///
/// Unlike [`parse`](crate::parse) this never builds an `Ast`; it returns the raw
/// token stream with byte spans so a client (such as the LSP semantic-tokens
/// provider) can classify each token without running the full pipeline.
///
/// # Errors
///
/// See [`lex`].
pub fn tokenize(source: &str) -> Result<Vec<Token>, LexError> {
    lex(source, 0)
}

mod cursor;
mod scan;

use self::cursor::Lexer;

#[cfg(test)]
mod tests;
