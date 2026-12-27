//! Minimal JSON parser + canonicalizer for trace frames.
//!
//! The reconcile trace format emits simple JSON objects (string / number / bool /
//! null leaves, shallow object and array nesting). Rather than pull in a JSON
//! dependency, we ship a tiny recursive-descent parser sufficient for trace
//! frames and a canonicalizer that sorts object keys and compacts whitespace.

/// A parsed JSON value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Json {
    /// `null`.
    Null,
    /// Boolean.
    Bool(bool),
    /// Number; preserved as its raw decimal text so `1` and `1.0` stay distinct
    /// (the trace format is exact on this point).
    Num(String),
    /// UTF-8 string value (un-escaped).
    Str(String),
    /// Ordered array of values.
    Arr(Vec<Json>),
    /// Object: ordered `(key, value)` pairs.
    Obj(Vec<(String, Json)>),
}

impl Json {
    /// Parses a complete JSON document from `input`, requiring the whole input
    /// to be consumed.
    ///
    /// # Errors
    /// Returns a descriptive message on any syntax error.
    pub(super) fn parse(input: &str) -> Result<Json, String> {
        let bytes = input.as_bytes();
        let mut p = Parser { bytes, pos: 0 };
        p.skip_ws();
        let value = p.parse_value()?;
        p.skip_ws();
        if p.pos != p.bytes.len() {
            return Err(format!("trailing characters at byte {}", p.pos));
        }
        Ok(value)
    }

    /// Renders the canonical (key-sorted, compact) form.
    #[must_use]
    pub(super) fn canonical(&self) -> String {
        let mut out = String::new();
        self.write(&mut out);
        out
    }

    fn write(&self, out: &mut String) {
        match self {
            Json::Null => out.push_str("null"),
            Json::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
            Json::Num(n) => out.push_str(n),
            Json::Str(s) => {
                out.push('"');
                for ch in s.chars() {
                    match ch {
                        '"' => out.push_str("\\\""),
                        '\\' => out.push_str("\\\\"),
                        '\n' => out.push_str("\\n"),
                        '\r' => out.push_str("\\r"),
                        '\t' => out.push_str("\\t"),
                        c => out.push(c),
                    }
                }
                out.push('"');
            }
            Json::Arr(items) => {
                out.push('[');
                for (i, v) in items.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    v.write(out);
                }
                out.push(']');
            }
            Json::Obj(pairs) => {
                let mut sorted: Vec<&(String, Json)> = pairs.iter().collect();
                sorted.sort_by(|a, b| a.0.cmp(&b.0));
                out.push('{');
                let mut first = true;
                for (k, v) in &sorted {
                    // `span` is a host-specific line:col reference and is not part
                    // of the canonical frame (reconcile-trace-format v1).
                    if k == "span" {
                        continue;
                    }
                    if !first {
                        out.push(',');
                    }
                    first = false;
                    out.push('"');
                    for ch in k.chars() {
                        if ch == '"' {
                            out.push_str("\\\"");
                        } else {
                            out.push(ch);
                        }
                    }
                    out.push_str("\":");
                    v.write(out);
                }
                out.push('}');
            }
        }
    }
}

mod parser;
mod string;

use self::parser::Parser;

#[cfg(test)]
mod tests;
