//! Shared constructor/lexeme helpers: `Expr` combinators, keyword
//! detection, diagnostics kind-names and string escape handling. Split out
//! of the former monolithic `parser.rs` (FLUX-088); the bodies are verbatim.

use flux_syntax::Span;

use crate::ast::{BinOp, Expr, ExprKind};
use crate::lexer::TokenKind;

// ----- free helpers --------------------------------------------------------

pub(crate) fn bin(op: BinOp, lhs: Expr, rhs: Expr, file_id: u32) -> Expr {
    let span = Span::new(file_id, lhs.span.start, rhs.span.end);
    Expr {
        kind: ExprKind::Binary {
            op,
            lhs: Box::new(lhs),
            rhs: Box::new(rhs),
        },
        span,
    }
}

impl Expr {
    /// A placeholder expression used transiently by `std::mem::replace` in
    /// `Parser::postfix_expr`, so a postfix operator can take ownership of the
    /// accumulated `Expr` without cloning it. Never observed: the caller
    /// immediately overwrites it with the real postfix node.
    pub(crate) fn placeholder() -> Expr {
        Expr {
            kind: ExprKind::Null,
            span: Span::new(0, 0, 0),
        }
    }
}

pub(crate) fn lit(kind: ExprKind, span: Span) -> Expr {
    Expr { kind, span }
}

pub(crate) fn is_operator(text: &str) -> bool {
    matches!(
        text,
        "+" | "-" | "*" | "/" | "%" | "==" | "!=" | "<=" | ">=" | "<" | ">"
    )
}

pub(crate) fn kind_name(kind: TokenKind) -> &'static str {
    match kind {
        TokenKind::Indent => "indented child",
        TokenKind::Dedent => "dedented line",
        TokenKind::Newline => "newline",
        TokenKind::Compo => "compo",
        TokenKind::Fn => "fn",
        TokenKind::Let => "let",
        TokenKind::If => "if",
        TokenKind::Else => "else",
        TokenKind::When => "when",
        TokenKind::Otherwise => "otherwise",
        TokenKind::Match => "match",
        TokenKind::Use => "use",
        TokenKind::Type => "type",
        TokenKind::Record => "record",
        TokenKind::Trait => "trait",
        TokenKind::Capability => "capability",
        TokenKind::State => "state",
        TokenKind::LBrace => "{",
        TokenKind::RBrace => "}",
        TokenKind::LParen => "(",
        TokenKind::RParen => ")",
        TokenKind::LBracket => "[",
        TokenKind::RBracket => "]",
        TokenKind::Colon => ":",
        TokenKind::Comma => ",",
        TokenKind::Eq => "=",
        TokenKind::FatArrow => "=>",
        TokenKind::Arrow => "->",
        TokenKind::Ident => "identifier",
        _ => "token",
    }
}

pub(crate) fn unescape(raw: &str) -> String {
    // Strip exactly one opening and one closing quote. `trim_matches('"')`
    // also stripped quotes that belong to the *content* — e.g. the pattern
    // `"a\""` (token text `"a\""`) lost its escaped trailing quote and
    // unescaped to `a` instead of `a"`.
    let inner = raw
        .strip_prefix('"')
        .and_then(|r| r.strip_suffix('"'))
        .unwrap_or(raw);
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            if let Some(next) = chars.next() {
                push_escape(&mut out, next);
            }
        } else {
            out.push(ch);
        }
    }
    out
}

pub(crate) fn push_escape(out: &mut String, next: char) {
    match next {
        '"' => out.push('"'),
        '{' => out.push('{'),
        '}' => out.push('}'),
        '\\' => out.push('\\'),
        'n' => out.push('\n'),
        't' => out.push('\t'),
        'r' => out.push('\r'),
        other => {
            out.push('\\');
            out.push(other);
        }
    }
}
