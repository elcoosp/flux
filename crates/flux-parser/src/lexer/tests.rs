//! Lexer unit tests, moved verbatim from the monolith (FLUX-088).

use super::*;

#[test]
fn lexes_optional_access() {
    let toks = lex("user?.name", 1).expect("lex");
    let kinds: Vec<&str> = toks
        .iter()
        .map(|t| match t.kind {
            TokenKind::Ident => "ident",
            TokenKind::QuestionDot => "?.",
            TokenKind::Dot => ".",
            TokenKind::Eof => "eof",
            _ => "other",
        })
        .collect();
    assert!(
        kinds.contains(&"?."),
        "expected a QuestionDot token in {kinds:?}"
    );
}

#[test]
fn binary_minus_without_spaces_parses() {
    let toks = lex("x-1", 1).expect("lex");
    let kinds: Vec<&str> = toks
        .iter()
        .map(|t| match t.kind {
            TokenKind::Ident => "ident",
            TokenKind::Int => "int",
            TokenKind::Float => "float",
            TokenKind::Minus => "minus",
            TokenKind::Eof => "eof",
            _ => "other",
        })
        .collect();
    assert_eq!(kinds, vec!["ident", "minus", "int", "eof"]);
}

#[test]
fn unary_minus_still_folds() {
    let toks = lex("-1", 1).expect("lex");
    let kinds: Vec<&str> = toks
        .iter()
        .map(|t| match t.kind {
            TokenKind::Int => "int",
            TokenKind::Float => "float",
            TokenKind::Minus => "minus",
            TokenKind::Eof => "eof",
            _ => "other",
        })
        .collect();
    assert_eq!(kinds, vec!["int", "eof"]);
}
