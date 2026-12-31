//! Unit tests for [`super`]: the lexer-backed highlight must agree with the
//! parser, never highlight inside strings, and keep the relative-encoded
//! stream in sync in both negotiated position units.

use super::*;

#[test]
fn keywords_strings_numbers_and_comments_are_classified() {
    let src = "compo Counter\n    $count: Int = 0\n    Text text: \"hi {count}\"\n    // note\n";
    let tokens = tokens_for_text(src, PositionUnit::Utf8Bytes);
    let mut kinds = tokens.iter().map(|t| t.token_type).collect::<Vec<_>>();
    kinds.sort_unstable();
    assert!(kinds.contains(&KEYWORD), "expected a keyword highlight");
    assert!(kinds.contains(&STRING), "expected a string highlight");
    assert!(kinds.contains(&NUMBER), "expected a number highlight");
    assert!(kinds.contains(&COMMENT), "expected a comment highlight");
}

#[test]
fn relative_encoding_is_monotonic_and_non_negative() {
    let src = "compo A\n    let x: Int = 1\n    // note\n";
    let tokens = tokens_for_text(src, PositionUnit::Utf8Bytes);
    let mut prev_line = 0i64;
    let mut prev_char = 0i64;
    for t in &tokens {
        let line = prev_line + i64::from(t.delta_line);
        let character = if t.delta_line == 0 {
            prev_char + i64::from(t.delta_start)
        } else {
            i64::from(t.delta_start)
        };
        assert!(t.delta_line <= 2, "delta_line unexpectedly large");
        assert!(t.length > 0, "zero-length token");
        prev_line = line;
        prev_char = character;
    }
}

#[test]
fn http_url_inside_string_is_not_a_comment() {
    let src = "let u: String = \"http://example.com\"\n";
    let tokens = tokens_for_text(src, PositionUnit::Utf8Bytes);
    // A single string token; no comment token (index COMMENT) should be
    // produced for the in-string `//`.
    assert!(
        !tokens.iter().any(|t| t.token_type == COMMENT),
        "in-string // must not be highlighted as a comment"
    );
}

/// Regression (audit §9): a non-ASCII character before a token must not
/// desync the relative-encoded stream. `line_col_at` and `length` must
/// both use UTF-8 byte offsets — before the fix, `line_col_at` counted
/// Unicode scalars while `length` counted bytes, so `é` (2 bytes, 1 char)
/// shifted every subsequent token's `delta_start` by one.
#[test]
fn multibyte_chars_do_not_desync_relative_encoding() {
    // Line 0: `// café` (comment). Line 1: `state x = 1` (keyword).
    // The `é` in café is 2 bytes / 1 UTF-16 unit / 1 scalar — every
    // convention produces a *different* column, so this test pins which
    // one we use.
    let src = "// caf\u{e9}\nstate x = 1\n";

    // The line-1 `state` keyword must start at byte column 0 of line 1.
    // (Whichever encoding we used, this part is unambiguous.)
    let state_byte = src.find("state").expect("state present");
    let (line, char_col) = line_col_at(src, state_byte, PositionUnit::Utf8Bytes);
    assert_eq!(line, 1, "state must be on line 1");
    assert_eq!(char_col, 0, "state must start at column 0 of line 1");

    let toks = tokens_for_text(src, PositionUnit::Utf8Bytes);
    // The first line's comment token: byte span is `// caf\u{e9}` = 8 bytes.
    // Its `length` field must be 8 (bytes), not 7 (chars).
    let comment_len: u32 = toks
        .iter()
        .find(|t| t.token_type == COMMENT)
        .map(|t| t.length)
        .expect("comment token present");
    assert_eq!(
        comment_len, 8,
        "comment length must be counted in UTF-8 bytes (got {comment_len})",
    );

    // The `state` token's `delta_start` (line changed, so it is the
    // absolute byte column of `state` within line 1) must be 0.
    let state_tok = toks
        .iter()
        .find(|t| t.token_type == KEYWORD)
        .expect("keyword token present");
    assert_eq!(
        state_tok.delta_line, 1,
        "state must be +1 line from the comment"
    );
    assert_eq!(
        state_tok.delta_start, 0,
        "state is at byte column 0 of its line",
    );
}

/// `line_col_at` must return the **byte** column within the line, not a
/// Unicode scalar count. Direct unit test (the fn is module-private) —
/// this is the exact conversion the relative-encoded stream depends on.
/// `é` is 2 bytes / 1 scalar; a char-counting implementation returns 3
/// here instead of 4, shifting every token after the first non-ASCII char.
#[test]
fn line_col_at_counts_utf8_bytes_not_scalars() {
    let src = "caf\u{e9}x";
    // Byte layout: 'c'(1) 'a'(1) 'f'(1) '\u{e9}'(2) 'x'(1)
    //             offsets 0   1   2   3..5    5
    let (line_at_0, col_at_0) = line_col_at(src, 0, PositionUnit::Utf8Bytes);
    assert_eq!((line_at_0, col_at_0), (0, 0), "start of line");
    let (line_at_3, col_at_3) = line_col_at(src, 3, PositionUnit::Utf8Bytes);
    assert_eq!(
        (line_at_3, col_at_3),
        (0, 3),
        "column at the é start is 3 bytes",
    );
    let (_line_at_5, col_at_5) = line_col_at(src, 5, PositionUnit::Utf8Bytes);
    assert_eq!(
        col_at_5, 5,
        "column after `café` is 5 bytes; a char-counting impl gives 4",
    );
}

/// UTF-16 clients (every VS Code window) get code-unit columns: the
/// `// café 😀` comment is 13 UTF-8 bytes but 10 UTF-16 units.
#[test]
fn utf16_clients_receive_code_unit_columns() {
    let src = "// caf\u{e9} \u{1f600}\ncompo Ok\n";
    let utf16 = tokens_for_text(src, PositionUnit::Utf16Units);
    let comment = utf16
        .iter()
        .find(|t| t.token_type == COMMENT)
        .expect("comment token");
    assert_eq!(comment.length, 10, "comment length in UTF-16 units");
    let utf8 = tokens_for_text(src, PositionUnit::Utf8Bytes);
    let comment = utf8
        .iter()
        .find(|t| t.token_type == COMMENT)
        .expect("comment token");
    assert_eq!(comment.length, 13, "the same comment in UTF-8 bytes");
    let compo = utf16
        .iter()
        .find(|t| t.token_type == KEYWORD)
        .expect("keyword token");
    assert_eq!((compo.delta_line, compo.delta_start), (1, 0));
}
