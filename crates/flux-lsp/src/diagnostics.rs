//! Compiler diagnostics for [`FluxLsp`]: parse-only, parse+type-check, and
//! the `LspDiagnostic` → LSP `Diagnostic` mappings (FLUX-025).

use async_lsp::lsp_types;
use async_lsp::lsp_types::{Diagnostic, DiagnosticSeverity};
use std::ops::ControlFlow;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use async_lsp::lsp_types::{DidChangeTextDocumentParams, PublishDiagnosticsParams};

use crate::util;
use crate::{FluxLsp, LspDiagnostic};

impl FluxLsp {
    /// Computes parse-only compiler diagnostics for `text`, mapping
    /// `flux-parser` parse errors into [`LspDiagnostic`]s.
    ///
    /// Parse errors themselves are returned in the `Vec`, never as an `Err`.
    #[must_use]
    pub fn diagnostics_for_text(&self, path: &std::path::Path, text: &str) -> Vec<LspDiagnostic> {
        let path_str = path.to_string_lossy().into_owned();
        let mut out = Vec::new();
        match flux_parser::parse(text, 0, &path_str) {
            Ok(_) => {}
            Err(err) => out.push(LspDiagnostic {
                line: err.location.line,
                character: err.location.column,
                length: err.span.len().max(1),
                severity: 1,
                message: err.message.clone(),
                source: "parse".to_owned(),
            }),
        }
        out
    }

    /// Maps a [`LspDiagnostic`] (1-based `line`/`character`) into an LSP
    /// [`Diagnostic`] with a [`Range`] (0-based, per the LSP spec).
    ///
    /// Audit fix: the diagnostic's `length` field is a **byte length** (the
    /// parser's span), but it was previously added directly to the
    /// **character** column to build the end position. That is correct only
    /// for ASCII sources — any non-ASCII character before the diagnostic
    /// shifts the underline to the wrong column. Now the caller passes the
    /// document `text`, and we compute the end from the byte delta in the
    /// document via the same offset-to-position routine used elsewhere
    /// (`util::offset_to_position`), so the end is UTF-8-correct.
    #[must_use]
    pub fn to_lsp_diagnostic_with_text(text: &str, d: &LspDiagnostic) -> Diagnostic {
        Self::to_diagnostic(text, d, util::PositionUnit::Utf8Bytes)
    }

    /// [`Self::to_lsp_diagnostic_with_text`] with the positions reported in
    /// the client's negotiated `unit` (UTF-16 code units for VS Code).
    pub(crate) fn to_diagnostic(
        text: &str,
        d: &LspDiagnostic,
        unit: util::PositionUnit,
    ) -> Diagnostic {
        // Reconstruct the byte offset of the start of the diagnostic from the
        // 1-based (line, character) pair. Flux source is UTF-8 and the
        // character column is a 1-based byte column today (see util.rs), so
        // we can index by bytes directly.
        let start_byte = util::position_to_offset(
            text,
            d.line.saturating_sub(1),
            d.character.saturating_sub(1),
            util::PositionUnit::Utf8Bytes,
        )
        .unwrap_or(0);
        let end_byte = start_byte
            .saturating_add(d.length)
            .min(u32::try_from(text.len()).unwrap_or(u32::MAX));
        let start = util::offset_to_position(text, start_byte, unit);
        let end = util::offset_to_position(text, end_byte, unit);
        Diagnostic {
            range: lsp_types::Range { start, end },
            severity: Some(DiagnosticSeverity::ERROR),
            source: Some(d.source.clone()),
            message: d.message.clone(),
            ..Default::default()
        }
    }

    /// Legacy form kept for callers that have no source text available; it
    /// treats `d.length` as a **character** count, which is exact for ASCII
    /// and safe-but-approximate otherwise.
    #[must_use]
    pub fn to_lsp_diagnostic(d: &LspDiagnostic) -> Diagnostic {
        let start = lsp_types::Position {
            line: d.line.saturating_sub(1),
            character: d.character.saturating_sub(1),
        };
        let end = lsp_types::Position {
            line: d.line.saturating_sub(1),
            character: d.character.saturating_sub(1) + d.length,
        };
        Diagnostic {
            range: lsp_types::Range { start, end },
            severity: Some(DiagnosticSeverity::ERROR),
            source: Some(d.source.clone()),
            message: d.message.clone(),
            ..Default::default()
        }
    }
}

/// A 1-based `line`/`character` position resolved from a type-checker span.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FluxTypeSpan {
    line: u32,
    character: u32,
}

/// Resolves a `TypeError`'s byte-offset span start into a 1-based line/column.
/// The type checker emits absolute byte offsets in its [`flux_syntax::Span`];
/// [`flux_parser::Location::from_offset`] is the same routine the parser uses.
#[must_use]
fn resolve_type_span(source: &str, offset: usize) -> FluxTypeSpan {
    let loc = flux_parser::Location::from_offset(source, offset);
    FluxTypeSpan {
        line: loc.line,
        character: loc.column,
    }
}

impl FluxLsp {
    /// Computes the full `parse -> type_check` diagnostics for `text` (FLUX-025).
    /// Reuses `flux_parser::parse` then `flux_types::type_check` so editor
    /// diagnostics match `flux dev`. Parse/type errors are tagged `source`
    /// `"parse"`/`"type"`. When parsing fails the type-checker is skipped.
    /// `types_enabled` selects whether type-checking runs (the `flux lsp --types`
    /// flag); when `false` this equals [`Self::diagnostics_for_text`].
    #[must_use]
    pub fn diagnostics_with_types(
        &self,
        path: &std::path::Path,
        text: &str,
        types_enabled: bool,
    ) -> Vec<LspDiagnostic> {
        let path_str = path.to_string_lossy().into_owned();
        let mut out = Vec::new();
        let ast = match flux_parser::parse(text, 0, &path_str) {
            Ok(ast) => ast,
            Err(err) => {
                out.push(LspDiagnostic {
                    line: err.location.line,
                    character: err.location.column,
                    length: err.span.len().max(1),
                    severity: 1,
                    message: err.message.clone(),
                    source: "parse".to_owned(),
                });
                return out;
            }
        };
        if !types_enabled {
            return out;
        }
        if let Err(type_err) = flux_types::type_check(&ast) {
            let FluxTypeSpan { line, character } =
                resolve_type_span(text, type_err.span.start as usize);
            let hint = type_err
                .hint
                .as_deref()
                .map(|h| format!(" (hint: {h})"))
                .unwrap_or_default();
            out.push(LspDiagnostic {
                line,
                character,
                length: type_err.span.len().max(1),
                severity: 1,
                message: format!("{}{}", type_err.message, hint),
                source: "type".to_owned(),
            });
        }
        out
    }
}

impl FluxLsp {
    /// Updates the in-memory document cache for `uri` and schedules a debounced
    /// re-analysis that publishes `window/publishDiagnostics` to the editor.
    ///
    /// Applied incrementally (the LSP client sends `TextDocumentContentChangeEvent`s
    /// with `range`), so this is the FLUX-029 incremental path: only the cached
    /// text is mutated, and the heavy `parse -> type_check` runs once per burst
    /// of keystrokes, not per keystroke.
    pub(crate) fn did_change(
        &mut self,
        params: DidChangeTextDocumentParams,
    ) -> ControlFlow<async_lsp::Result<()>> {
        let uri = params.text_document.uri.clone();
        let version = params.text_document.version;
        // Fold the incremental content changes into the cached document.
        let mut docs = match self.documents.lock() {
            Ok(guard) => guard,
            Err(_) => {
                return ControlFlow::Break(Err(async_lsp::ResponseError::new(
                    async_lsp::ErrorCode::INTERNAL_ERROR,
                    "state mutex poisoned",
                )
                .into()));
            }
        };
        let text = docs.entry(uri.clone()).or_default();
        for change in params.content_changes {
            match change.range {
                // Incremental: apply the edit at the given range.
                Some(range) => {
                    if let Some(updated) =
                        crate::util::apply_range_edit(text, range, &change.text, self.position_unit)
                    {
                        *text = updated;
                    } else {
                        // An incremental change whose range could not be mapped
                        // onto the cached document (a non-conformant or
                        // out-of-sync client). We **cannot** fall back to
                        // `*text = change.text`: for an incremental change,
                        // `change.text` is the *replacement fragment*, not the
                        // whole document, so assigning it would silently
                        // truncate the buffer to a few bytes — corrupting every
                        // subsequent diagnostic and symbol lookup until a full
                        // sync arrives. Leave the document at its previous
                        // (correct) state and log; the next `range: None`
                        // change resynchronises.
                        tracing::warn!(
                            uri = %uri,
                            "incremental LSP edit range could not be mapped; \
                             leaving document unchanged (awaiting full sync)"
                        );
                    }
                }
                // Full document sync: the client sent the entire new text.
                None => *text = change.text,
            }
        }
        drop(docs);

        // Record this version and schedule a debounced publish tied to it.
        let mut versions = match self.versions.lock() {
            Ok(guard) => guard,
            Err(_) => {
                return ControlFlow::Break(Err(async_lsp::ResponseError::new(
                    async_lsp::ErrorCode::INTERNAL_ERROR,
                    "state mutex poisoned",
                )
                .into()));
            }
        };
        let counter = versions
            .entry(uri.clone())
            .or_insert_with(|| Arc::new(AtomicU32::new(0)));
        let my_version = counter.fetch_add(1, Ordering::SeqCst) + 1;
        let counter = Arc::clone(counter);
        drop(versions);

        if let Some(client) = self.client.clone() {
            let uri_for_task = uri.clone();
            let path = std::path::PathBuf::from(uri.path());
            let unit = self.position_unit;
            let text = match self.documents.lock() {
                Ok(docs) => docs.get(&uri).cloned().unwrap_or_default(),
                Err(_) => {
                    return ControlFlow::Break(Err(async_lsp::ResponseError::new(
                        async_lsp::ErrorCode::INTERNAL_ERROR,
                        "state mutex poisoned",
                    )
                    .into()));
                }
            };
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_millis(FluxLsp::DEBOUNCE_MS)).await;
                // A newer edit superseded this one — skip the stale publish.
                if counter.load(Ordering::SeqCst) != my_version {
                    return;
                }
                let server = FluxLsp::new();
                let diags = server.diagnostics_with_types(&path, &text, true);
                let lsp_diags: Vec<Diagnostic> = diags
                    .iter()
                    .map(|d| FluxLsp::to_diagnostic(&text, d, unit))
                    .collect();
                let _ = client.notify::<lsp_types::notification::PublishDiagnostics>(
                    PublishDiagnosticsParams {
                        uri: uri_for_task,
                        diagnostics: lsp_diags,
                        version: Some(version),
                    },
                );
            });
        }
        ControlFlow::Continue(())
    }
}
