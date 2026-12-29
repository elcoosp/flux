//! `flux.toml` dependency bookkeeping for `flux add`.
//!
//! Reads and patches the project config with a surgical, line-oriented edit —
//! the file is the user's document, so comments and formatting outside the
//! touched lines are preserved byte-for-byte (a full TOML deserialize →
//! serialize round-trip would rewrite the whole file and destroy them).
//!
//! The tracked subset is the exact shape this tool writes:
//! - section headers: `[name]`
//! - entries in tracked sections: `key = "value"` (bare quoted string)
//!
//! Anything else inside a tracked section (`[dependencies]`, `[registry]`) —
//! an unquoted value, an inline table, an array — is reported as an error
//! naming the line, never silently mis-parsed. Untracked sections and
//! free-form text elsewhere are ignored.

use anyhow::bail;

/// The section `flux add` records dependencies under.
const DEPENDENCIES_SECTION: &str = "dependencies";
/// The section holding the registry URL.
const REGISTRY_SECTION: &str = "registry";

/// One parsed line of the tracked subset.
enum Line<'a> {
    /// `[section]` (possibly with a trailing comment).
    Section(&'a str),
    /// `key = "value"`.
    Entry(&'a str, &'a str),
    /// A `key = …` line whose value is not a bare quoted string.
    Malformed,
    /// Blank or free-form (comment-only, or a line outside tracked sections
    /// this tool does not interpret).
    Other,
}

/// Strips a trailing comment (` #` or later) from a line, respecting quoted
/// strings: a `#` inside quotes is literal text.
fn strip_comment(line: &str) -> &str {
    let mut in_quotes = false;
    let bytes = line.as_bytes();
    for (index, byte) in bytes.iter().enumerate() {
        match byte {
            b'"' => in_quotes = !in_quotes,
            b'#' if !in_quotes && (index == 0 || bytes[index - 1].is_ascii_whitespace()) => {
                return &line[..index];
            }
            _ => {}
        }
    }
    line
}

/// Classifies one config line of the tracked subset.
fn classify(line: &str) -> Line<'_> {
    let trimmed = strip_comment(line).trim();
    if trimmed.is_empty() {
        return Line::Other;
    }
    if trimmed.starts_with('[') && trimmed.ends_with(']') {
        return Line::Section(trimmed[1..trimmed.len() - 1].trim());
    }
    if let Some((key, value)) = trimmed.split_once('=') {
        let key = key.trim();
        let value = value.trim();
        if !key.is_empty() && value.len() >= 2 && value.starts_with('"') && value.ends_with('"') {
            return Line::Entry(key, &value[1..value.len() - 1]);
        }
        return Line::Malformed;
    }
    Line::Other
}

/// Returns the registry URL configured under `[registry] url`, if any.
///
/// # Errors
///
/// Returns an error when a line inside `[registry]` uses an unsupported
/// value shape (naming the 1-based line number).
pub(crate) fn registry_url(config: &str) -> anyhow::Result<Option<String>> {
    scan_section(config, REGISTRY_SECTION, "url")
}

/// Returns `true` when `[dependencies]` already declares `package`.
///
/// # Errors
///
/// Returns an error when a line inside `[dependencies]` uses an unsupported
/// value shape.
pub(crate) fn declares_dependency(config: &str, package: &str) -> anyhow::Result<bool> {
    Ok(scan_section(config, DEPENDENCIES_SECTION, package)?.is_some())
}

/// Finds `key` inside `section`, returning its value.
///
/// Quoted-string entries are recognized; any other `key = …` shape *inside*
/// the tracked section is an error (this tool must never mis-read what it
/// cannot faithfully parse). Lines outside the section are ignored, so
/// untracked sections keep any TOML shape.
fn scan_section(config: &str, section: &str, key: &str) -> anyhow::Result<Option<String>> {
    let mut inside = false;
    for (index, line) in config.lines().enumerate() {
        match classify(line) {
            Line::Section(name) => inside = name.eq_ignore_ascii_case(section),
            Line::Entry(entry_key, value) if inside => {
                if entry_key.eq_ignore_ascii_case(key) {
                    return Ok(Some(value.to_owned()));
                }
            }
            Line::Malformed if inside => {
                bail!(
                    "unsupported entry shape at flux.toml line {}: `{}` — tracked sections \
                     accept `key = \"value\"` lines only",
                    index + 1,
                    line.trim()
                );
            }
            _ => {}
        }
    }
    Ok(None)
}

/// Returns `config` with `package = "<pin>"` recorded under
/// `[dependencies]`.
///
/// The edit is surgical: the entry is inserted immediately after the
/// `[dependencies]` header (or the header is appended at the end), so every
/// other byte of the file — comments, blank lines, other sections — is
/// preserved.
///
/// # Errors
///
/// Returns an error when the package is already declared (re-adding is a
/// user decision, not a silent overwrite) or when the section holds an
/// unsupported entry shape.
pub(crate) fn record_dependency(config: &str, package: &str, pin: &str) -> anyhow::Result<String> {
    if declares_dependency(config, package)? {
        bail!("package `{package}` is already declared under [dependencies]");
    }
    let entry = format!("{package} = \"{}\"", escape(pin));
    let mut out = String::with_capacity(config.len() + entry.len() + 2);
    let mut inserted = false;
    for line in config.lines() {
        out.push_str(line);
        out.push('\n');
        if !inserted
            && matches!(classify(line), Line::Section(name) if name.eq_ignore_ascii_case(DEPENDENCIES_SECTION))
        {
            out.push_str(&entry);
            out.push('\n');
            inserted = true;
        }
    }
    if !inserted {
        if !out.ends_with('\n') {
            out.push('\n');
        }
        out.push_str("\n[dependencies]\n");
        out.push_str(&entry);
        out.push('\n');
    }
    Ok(out)
}

/// Escapes a value for a double-quoted TOML string.
fn escape(value: &str) -> String {
    value.replace('\\', "\\\\").replace('"', "\\\"")
}

#[cfg(test)]
mod tests {
    use super::{declares_dependency, record_dependency, registry_url};

    const BASE_CONFIG: &str = "\
[project]
name = \"deckapp\"
entry = \"main.flux\"

[dev]
ws_port = 7331
http_port = 7332
";

    #[test]
    fn reads_the_registry_url_from_config() {
        let config = format!("{BASE_CONFIG}\n[registry]\nurl = \"https://example.com/registry\"\n");
        assert_eq!(
            registry_url(&config).expect("parses"),
            Some("https://example.com/registry".to_owned())
        );
    }

    #[test]
    fn registry_url_is_none_without_the_section() {
        assert_eq!(registry_url(BASE_CONFIG).expect("parses"), None);
    }

    #[test]
    fn comments_and_quoted_hashes_do_not_confuse_the_reader() {
        let config = "\
[registry]
# url = \"https://commented-out.example\"
url = \"https://example.com/r#anchor-not-a-comment\"
";
        assert_eq!(
            registry_url(config).expect("parses"),
            Some("https://example.com/r#anchor-not-a-comment".to_owned())
        );
    }

    #[test]
    fn unsupported_value_shapes_are_named_with_their_line() {
        let config = "[registry]\nurl = https://unquoted.example\n";
        let err = registry_url(config).expect_err("unquoted values are rejected");
        assert!(err.to_string().contains("line 2"), "names the line: {err}");
    }

    #[test]
    fn record_appends_a_dependencies_section() {
        let updated = record_dependency(BASE_CONFIG, "deck", "abc123").expect("records");
        assert!(updated.contains("[dependencies]\ndeck = \"abc123\""));
        // Everything else is preserved byte-for-byte.
        assert!(updated.starts_with(BASE_CONFIG));
        assert!(declares_dependency(&updated, "deck").expect("parses"));
    }

    #[test]
    fn record_inserts_after_the_header_preserving_comments() {
        let config = "[dependencies]\n# pinned by hand\ncards = \"deadbeef\"\n";
        let updated = record_dependency(config, "deck", "abc123").expect("records");
        assert!(
            updated.contains("[dependencies]\ndeck = \"abc123\"\n# pinned by hand"),
            "insertion lands right after the header, comment kept: {updated}"
        );
    }

    #[test]
    fn record_refuses_a_duplicate_dependency() {
        let config = "[dependencies]\ndeck = \"abc123\"\n";
        let err = record_dependency(config, "deck", "def456").expect_err("duplicate refused");
        assert!(err.to_string().contains("already declared"), "{err}");
    }

    #[test]
    fn sections_match_case_insensitively_and_outside_lines_are_ignored() {
        let config = "[project]\nname = \"deckapp\"\n\n[DEPENDENCIES]\ncards = \"aa\"\n";
        assert!(declares_dependency(config, "cards").expect("parses"));
        assert!(!declares_dependency(config, "deck").expect("parses"));
        assert!(!declares_dependency(BASE_CONFIG, "deck").expect("parses"));
    }
}
