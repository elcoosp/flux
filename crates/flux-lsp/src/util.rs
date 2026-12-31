//! Shared helpers for translating between LSP positions and Flux byte spans.
//!
//! **Encoding contract (LSP 3.17 §Position Encoding):** the unit a client's
//! `Position.character` and semantic-token offsets are counted in is
//! *negotiated* at `initialize` ([`PositionUnit::negotiate`]). UTF-16 code
//! units are the spec default — and the only unit VS Code's client accepts,
//! which rejects a server that answers anything else — while UTF-8 byte
//! columns are used only with a client that offered `utf-8`. Flux spans are
//! UTF-8 byte offsets, so every conversion here takes the negotiated unit:
//! `position_to_offset` (client → bytes) and `offset_to_position` /
//! `span_to_range` (bytes → client), the same for `semantic_tokens`. Answering
//! `utf-8` unconditionally (the pre-FLUX-026 behaviour) left the VS Code
//! extension's language client stopped, so no diagnostic ever reached the
//! editor.
//!
//! All conversions are pure functions of the document text.

use async_lsp::lsp_types::{InitializeParams, Position, PositionEncodingKind, Range};
use flux_syntax::Span;

/// The unit `Position.character` and semantic-token offsets are counted in for
/// the connected client.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum PositionUnit {
    /// UTF-16 code units: the LSP default, used unless the client offers UTF-8.
    #[default]
    Utf16Units,
    /// UTF-8 bytes: used only when the client listed `utf-8` in
    /// `capabilities.general.positionEncodings`.
    Utf8Bytes,
}

impl PositionUnit {
    /// The unit negotiated from the client's `initialize` `params`: UTF-8 when
    /// it was offered, the UTF-16 default otherwise.
    #[must_use]
    pub(crate) fn negotiate(params: &InitializeParams) -> Self {
        let offered = params
            .capabilities
            .general
            .as_ref()
            .and_then(|general| general.position_encodings.as_deref())
            .unwrap_or_default();
        if offered.contains(&PositionEncodingKind::UTF8) {
            Self::Utf8Bytes
        } else {
            Self::Utf16Units
        }
    }

    /// The `positionEncoding` capability value to declare for this unit.
    #[must_use]
    pub(crate) fn declared(self) -> PositionEncodingKind {
        match self {
            Self::Utf8Bytes => PositionEncodingKind::UTF8,
            Self::Utf16Units => PositionEncodingKind::UTF16,
        }
    }

    /// How many units `ch` occupies (a `char` is at most 4 bytes / 2 units).
    fn per_char(self, ch: char) -> u32 {
        match self {
            Self::Utf8Bytes => u32::try_from(ch.len_utf8()).unwrap_or(u32::MAX),
            Self::Utf16Units => u32::try_from(ch.len_utf16()).unwrap_or(u32::MAX),
        }
    }

    /// The number of units in `text`.
    pub(crate) fn count(self, text: &str) -> u32 {
        text.chars().map(|ch| self.per_char(ch)).sum()
    }
}

/// `index` as a byte offset, clamping (documents are far below 4 GiB).
fn byte_offset(index: usize) -> u32 {
    u32::try_from(index).unwrap_or(u32::MAX)
}

/// Converts a 0-based `(line, character)` LSP position into a 0-based byte
/// offset within `text`, or `None` if the position is past the end of the file.
///
/// Counts `line` by scanning for `\n` boundaries and `character` in `unit`
/// within the target line. Returns `None` only for a line past EOF; an
/// in-range-but-truncated column clamps to the end of that line.
#[must_use]
pub(crate) fn position_to_offset(
    text: &str,
    line: u32,
    character: u32,
    unit: PositionUnit,
) -> Option<u32> {
    let mut current_line: u32 = 0;
    let mut column: u32 = 0;
    for (idx, ch) in text.char_indices() {
        if current_line == line && column >= character {
            return Some(byte_offset(idx));
        }
        if ch == '\n' {
            // Audit fix: a column past the end of a *non-last* line clamps to
            // this line's newline offset, not to end-of-file — the trailing
            // `text.len()` fallback would corrupt `apply_range_edit` (a valid
            // edit's replacement was spliced at the wrong offset).
            if current_line == line {
                return Some(byte_offset(idx));
            }
            current_line += 1;
            column = 0;
        } else {
            column += unit.per_char(ch);
        }
    }
    // Past the final newline: `line` is valid, clamp to EOF.
    if current_line >= line {
        return Some(byte_offset(text.len()));
    }
    None
}

/// Converts a byte [`Span`] into an LSP [`Range`] (0-based line/column in
/// `unit`).
///
/// Returns a zero-width range when `span` is empty so the editor can still
/// place a cursor at the definition.
#[must_use]
pub(crate) fn span_to_range(text: &str, span: Span, unit: PositionUnit) -> Range {
    let start = offset_to_position(text, span.start, unit);
    let end = if span.is_empty() {
        start
    } else {
        offset_to_position(text, span.end, unit)
    };
    Range { start, end }
}

/// Converts a 0-based byte `offset` into an LSP [`Position`] (line/column in
/// `unit`).
#[must_use]
pub(crate) fn offset_to_position(text: &str, offset: u32, unit: PositionUnit) -> Position {
    let offset = offset.min(byte_offset(text.len()));
    let mut line: u32 = 0;
    let mut line_start: u32 = 0;
    for (idx, ch) in text.char_indices() {
        if byte_offset(idx) >= offset {
            break;
        }
        if ch == '\n' {
            line += 1;
            line_start = byte_offset(idx + 1);
        }
    }
    let column = unit.count(&text[line_start as usize..offset as usize]);
    Position {
        line,
        character: column,
    }
}

/// Applies one incremental LSP content change (with a `range`) to `text`,
/// returning the updated document, or `None` if the range cannot be mapped
/// (so the caller can fall back to a full replace).
///
/// The LSP range's line/column pair is in the client's negotiated `unit`; the
/// replaced byte span `[start, end)` is swapped for `replacement`.
#[must_use]
pub(crate) fn apply_range_edit(
    text: &str,
    range: Range,
    replacement: &str,
    unit: PositionUnit,
) -> Option<String> {
    let start = position_to_offset(text, range.start.line, range.start.character, unit)? as usize;
    let end = position_to_offset(text, range.end.line, range.end.character, unit)? as usize;
    if start > end || end > text.len() {
        return None;
    }
    let mut updated = String::with_capacity(text.len() + replacement.len());
    updated.push_str(&text[..start]);
    updated.push_str(replacement);
    updated.push_str(&text[end..]);
    Some(updated)
}

#[cfg(test)]
mod tests {
    use super::{PositionUnit, offset_to_position, position_to_offset, span_to_range};
    use flux_syntax::Span;

    /// `é` is 2 UTF-8 bytes / 1 UTF-16 unit; `😀` is 4 bytes / 2 units.
    const SOURCE: &str = "// caf\u{e9} \u{1f600}\ncompo Ok\n";

    #[test]
    fn utf16_positions_count_code_units_while_utf8_counts_bytes() {
        // The `c` of `compo` is the first char of line 1 in both units.
        let compo = super::byte_offset(SOURCE.find("compo").expect("compo present"));
        assert_eq!(
            offset_to_position(SOURCE, compo, PositionUnit::Utf16Units).character,
            0
        );
        assert_eq!(
            offset_to_position(SOURCE, compo, PositionUnit::Utf8Bytes).character,
            0
        );

        // Byte 6 is the `é` of line 0: column 6 in both units.
        assert_eq!(
            offset_to_position(SOURCE, 6, PositionUnit::Utf8Bytes).character,
            6
        );
        assert_eq!(
            offset_to_position(SOURCE, 6, PositionUnit::Utf16Units).character,
            6
        );
        // Byte 9 is the `😀`: column 9 in bytes, 8 in UTF-16 units.
        assert_eq!(
            offset_to_position(SOURCE, 9, PositionUnit::Utf8Bytes).character,
            9
        );
        assert_eq!(
            offset_to_position(SOURCE, 9, PositionUnit::Utf16Units).character,
            8
        );
        // The newline after `😀` (byte 13): column 13 in bytes, 10 in units.
        assert_eq!(
            offset_to_position(SOURCE, 13, PositionUnit::Utf8Bytes).character,
            13
        );
        assert_eq!(
            offset_to_position(SOURCE, 13, PositionUnit::Utf16Units).character,
            10
        );
    }

    #[test]
    fn utf16_columns_map_back_to_the_same_byte_in_both_units() {
        for (unit, column_of_newline) in [
            (PositionUnit::Utf8Bytes, 13),
            (PositionUnit::Utf16Units, 10),
        ] {
            let position = offset_to_position(SOURCE, 13, unit);
            assert_eq!(
                position.character, column_of_newline,
                "line 0's newline in {unit:?}"
            );
            assert_eq!(
                position_to_offset(SOURCE, 0, column_of_newline, unit),
                Some(13)
            );
        }
        // A column past the end of line 0 clamps to that line's newline.
        assert_eq!(
            position_to_offset(SOURCE, 0, 99, PositionUnit::Utf16Units),
            Some(13)
        );
        // A line past EOF is `None`; EOF itself clamps.
        assert_eq!(
            position_to_offset(SOURCE, 5, 0, PositionUnit::Utf16Units),
            None
        );
        assert_eq!(
            position_to_offset(SOURCE, 2, 0, PositionUnit::Utf16Units),
            Some(23)
        );
    }

    #[test]
    fn span_to_range_reports_the_end_in_the_negotiated_unit() {
        let span = Span::new(0, 9, 13); // the `😀`
        assert_eq!(
            span_to_range(SOURCE, span, PositionUnit::Utf8Bytes)
                .end
                .character,
            13
        );
        assert_eq!(
            span_to_range(SOURCE, span, PositionUnit::Utf16Units)
                .end
                .character,
            10
        );
    }
}
