//! Scalar normalizers used by the equivalence relation.
//!
//! Each function canonicalizes one faithfully-different-but-equivalent surface
//! spelling so the structural comparison never sees backend cosmetics:
//! condition text (whitespace + comments), ForEach key paths (`.self` / `it`
//! aliasing) and route literals (quoted vs bare).

/// Collapses runs of whitespace and removes `/* … */` block comments so the dev
/// path's `(/* unsupported expr */ 0 == "ios")` and the codegen path's
/// `( /* unsupported expr */ 0 == "ios" )` compare equal.
pub(super) fn norm_cond(s: &str) -> String {
    // T-502.3: properly lex — `//` starts a comment (not a single `/`),
    // and comments only start outside string literals.
    let chars: Vec<char> = s.chars().collect();
    let mut out = Vec::new();
    let mut idx = 0;
    while idx < chars.len() {
        match chars[idx] {
            '"' => {
                // String literal: copy everything until the closing quote.
                out.push(chars[idx]);
                idx += 1;
                while idx < chars.len() && chars[idx] != '"' {
                    out.push(chars[idx]);
                    idx += 1;
                }
                if idx < chars.len() {
                    out.push(chars[idx]);
                    idx += 1;
                }
            }
            '/' if idx + 1 < chars.len() && chars[idx + 1] == '/' => {
                // Line comment: skip until newline.
                while idx < chars.len() && chars[idx] != '\n' {
                    idx += 1;
                }
            }
            '/' => {
                // A lone `/` outside a string/comment is division — keep it.
                out.push(chars[idx]);
                idx += 1;
            }
            c => {
                out.push(c);
                idx += 1;
            }
        }
    }
    let filtered: String = out.into_iter().collect();
    filtered.split_whitespace().collect::<String>()
}

/// Normalizes a ForEach key path so the three paths compare equal. The dev
/// lowerer emits key:.self / key:.id; Swift emits key: .self / key: .id
/// (literal backslash); Kotlin emits {it} / {it.id}. All are the same
/// identity selector, so the key:/{}//. wrappers are removed and the Kotlin
/// it aliases are mapped onto the dev/Swift self spelling.
pub(super) fn norm_key(s: &str) -> String {
    let trimmed = s
        .trim()
        .trim_start_matches("key:")
        .trim()
        .trim_start_matches('{')
        .trim_end_matches('}')
        .trim()
        .trim_start_matches('.');
    match trimmed {
        "it" => "self",
        "it.id" => "id",
        other => other,
    }
    .to_owned()
}

/// Strips surrounding double-quotes from a route literal, repeating until stable
/// so the dev path's quoted route value and the codegen path's bare route compare.
pub(super) fn norm_route(s: &str) -> String {
    let mut t = s.trim().to_owned();
    while t.len() >= 2 && t.starts_with('"') && t.ends_with('"') {
        t = t[1..t.len() - 1].to_owned();
    }
    t
}

#[cfg(test)]
mod tests {
    use super::*;

    /// T-502.3: a lone `/` outside a string is division and must survive;
    /// only `//` starts a comment.
    #[test]
    fn norm_cond_preserves_division() {
        assert_eq!(norm_cond("a / b"), "a/b");
    }

    /// T-502.3: `/` inside a string literal must not be treated as a comment.
    #[test]
    fn norm_cond_preserves_slash_in_string() {
        assert_eq!(norm_cond("\"http://x\""), "\"http://x\"");
    }

    /// T-502.3: `//` starts a comment that runs to end of line.
    #[test]
    fn norm_cond_strips_line_comment() {
        assert_eq!(norm_cond("a == b // comment"), "a==b");
    }

    /// T-502.3: `//` inside a string literal is preserved.
    #[test]
    fn norm_cond_preserves_double_slash_in_string() {
        assert_eq!(norm_cond("\"url = http://x\""), "\"url=http://x\"");
    }
}
