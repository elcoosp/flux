//! Depth guards: the bracket pre-scan and the recursion ceilings that
//! reject pathological nesting before the recursive-descent path can
//! overflow the stack. Split out of the former monolithic `parser.rs`
//! (FLUX-088); the bodies are verbatim.

use flux_syntax::Span;

use crate::error::Location;
use crate::error::ParseError;
use crate::error::line_at;

/// Maximum bracket-nesting depth (`{}` / `[]` / `()`) accepted before the source
/// is rejected with an actionable diagnostic instead of overflowing the call
/// stack.
///
/// The value is deliberately small: the recursive-descent path uses ~10 frames
/// per nesting level, so a limit of a few hundred would still overflow an 8 MiB
/// thread stack. 16 is generous for real Flux — the surface grammar's deepest
/// realistic structure is a nested view tree a handful of levels deep — and it
/// matches the pre-round-11 `{}`-only limit exactly, so no previously-accepted
/// source regresses.
const MAX_NESTING_DEPTH: usize = 16;

/// Maximum expression/type/statement recursion depth accepted before the
/// parser rejects the input with `"expression nesting too deep"` (T-604.2).
pub(crate) const MAX_PARSE_DEPTH: usize = 512;

/// Rejects source whose bracket nesting — `{...}`, `[...]`, or `(...)` — exceeds
/// [`MAX_NESTING_DEPTH`], so deeply nested input fails fast with an actionable
/// diagnostic instead of overflowing the parser thread's stack.
///
/// Round-11 fix: the previous `check_brace_depth` counted only `{}`. A source
/// of the form `Text(text: [[[[...]]]])` bypassed the pre-scan entirely, and
/// the recursive-descent path (`expr → assign → or → and → cmp → add → mul →
/// unary → postfix → primary → list_lit/paren → expr`, ~10 stack frames per
/// level) overflowed the 8 MiB test/main-thread stack at ~50–100 nesting
/// levels — well before the `MAX_PARSE_DEPTH = 512` recursion guard fired.
/// Counting every bracket opener in the pre-scan closes the DoS at O(n) before
/// any recursion.
pub(crate) fn check_nesting_depth(source: &str, file_id: u32, path: &str) -> Option<ParseError> {
    let mut depth = 0usize;
    let mut chars = source.char_indices().peekable();
    while let Some((offset, c)) = chars.next() {
        match c {
            '/' if matches!(chars.peek(), Some(&(_, '/'))) => {
                // Line comments are trivia: brackets inside them (commented-out
                // code, TODO lists) must not count toward nesting depth, and a
                // run of unbalanced openers in comments used to spuriously
                // reject valid files. Skip to end of line.
                for (_, ch) in chars.by_ref() {
                    if ch == '\n' {
                        break;
                    }
                }
            }
            '"' => {
                // Skip string literals so braces inside them don't count.
                let mut interp = 0usize;
                while let Some((_, ch)) = chars.next() {
                    match ch {
                        '\\' => {
                            chars.next();
                        }
                        '{' => {
                            interp += 1;
                            // String-interpolation braces bypass the
                            // bracket grammar, so without this they were
                            // invisible to the pre-scan and `{ "{ "{ … }" }" }`
                            // recursed unbounded (one sub-parser per level)
                            // before `MAX_PARSE_DEPTH` could fire. Fold them
                            // into the same early-reject budget.
                            depth += 1;
                            if depth > MAX_NESTING_DEPTH {
                                return Some(ParseError {
                                    message: format!(
                                        "nesting exceeds the maximum depth of {MAX_NESTING_DEPTH}"
                                    ),
                                    hint: Some(
                                        "extract the inner expression or view into its own \
                                         `compo` \u{2014} deeply nested trees are also slower to \
                                         diff and harder to read"
                                            .to_owned(),
                                    ),
                                    span: Span::new(file_id, offset as u32, offset as u32 + 1),
                                    location: Location::from_offset(source, offset),
                                    path: path.to_owned(),
                                    line_text: line_at(source, offset),
                                });
                            }
                        }
                        '}' => {
                            interp = interp.saturating_sub(1);
                            depth = depth.saturating_sub(1);
                        }
                        '"' if interp == 0 => break,
                        '\n' => break,
                        _ => {}
                    }
                }
            }
            '{' | '[' | '(' => {
                depth += 1;
                if depth > MAX_NESTING_DEPTH {
                    return Some(ParseError {
                        message: format!(
                            "nesting exceeds the maximum depth of {MAX_NESTING_DEPTH}"
                        ),
                        hint: Some(
                            "extract the inner expression or view into its own \
                             `compo` \u{2014} deeply nested trees are also slower to \
                             diff and harder to read"
                                .to_owned(),
                        ),
                        span: Span::new(file_id, offset as u32, offset as u32 + 1),
                        location: Location::from_offset(source, offset),
                        path: path.to_owned(),
                        line_text: line_at(source, offset),
                    });
                }
            }
            '}' | ']' | ')' => {
                // Closing bracket leaves the current group, so true nesting
                // depth drops. Without this the counter only ever grew and any
                // file with more than `MAX_NESTING_DEPTH` openers total (e.g. a
                // real app with >16 components) was wrongly rejected.
                depth = depth.saturating_sub(1);
            }
            _ => {}
        }
    }
    None
}
