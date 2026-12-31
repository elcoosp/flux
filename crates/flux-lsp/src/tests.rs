//! `flux-lsp` unit tests, moved verbatim from the monolith (FLUX-088).

use super::*;

use async_lsp::lsp_types::{
    DidOpenTextDocumentParams, GotoDefinitionParams, GotoDefinitionResponse, TextDocumentItem,
};

use async_lsp::LanguageServer;

use std::io::Write;

fn fixture(content: &str) -> std::path::PathBuf {
    let mut f = tempfile::NamedTempFile::new().expect("temp file");
    f.write_all(content.as_bytes()).expect("write");
    f.into_temp_path().keep().expect("keep")
}

#[test]
fn diagnostics_reports_parse_error_with_lsp_position() {
    // A malformed component body (mirrors flux-cli's existing test).
    let path = fixture("compo Broken\n  if true {\n");
    let text = std::fs::read_to_string(&path).expect("read");
    let diags = FluxLsp::new().diagnostics_for_text(&path, &text);
    assert_eq!(diags.len(), 1);
    let d = &diags[0];
    assert_eq!(d.line, 3);
    assert_eq!(d.character, 1);
    assert_eq!(d.severity, 1);
    assert_eq!(d.source, "parse");
    assert!(!d.message.is_empty());

    let lsp = FluxLsp::to_lsp_diagnostic(d);
    assert_eq!(lsp.range.start.line, 2);
    assert_eq!(lsp.range.start.character, 0);
}

#[test]
fn diagnostics_is_empty_for_well_formed_source() {
    let path = fixture("compo Ok\n  Text(text: \"hi\")\n");
    let text = std::fs::read_to_string(&path).expect("read");
    let diags = FluxLsp::new().diagnostics_for_text(&path, &text);
    assert!(diags.is_empty(), "expected no diagnostics, got: {diags:?}");
}

#[test]
fn diagnostics_with_types_reports_type_error_with_hint() {
    let src = "compo Bad\n  let s = 1 + \"not a number\"\n\n";
    let path = fixture(src);
    let text = std::fs::read_to_string(&path).expect("read");
    let diags = FluxLsp::new().diagnostics_with_types(&path, &text, true);
    let type_diag = diags
        .iter()
        .find(|d| d.source == "type")
        .expect("expected a type-source diagnostic");
    assert!(!type_diag.message.is_empty());
    assert!(
        type_diag.message.contains("hint"),
        "type diagnostic must carry a how-hint: {type_diag:?}"
    );
    assert!(type_diag.line >= 1);
    assert_eq!(type_diag.severity, 1);
    assert_eq!(type_diag.source, "type");
}

#[test]
fn diagnostics_with_types_flags_parse_error_without_running_types() {
    let src = "compo Broken\n  if true {\n";
    let path = fixture(src);
    let text = std::fs::read_to_string(&path).expect("read");
    let diags = FluxLsp::new().diagnostics_with_types(&path, &text, true);
    assert!(diags.iter().any(|d| d.source == "parse"));
    assert!(!diags.iter().any(|d| d.source == "type"));
}

#[test]
fn diagnostics_with_types_disabled_skips_type_check() {
    let src = "compo Bad\n  let s = 1 + \"not a number\"\n\n";
    let path = fixture(src);
    let text = std::fs::read_to_string(&path).expect("read");
    let diags = FluxLsp::new().diagnostics_with_types(&path, &text, false);
    assert!(
        !diags.iter().any(|d| d.source == "type"),
        "types disabled must skip type-check"
    );
}

#[test]
fn diagnostics_with_types_serializes_like_cli_contract() {
    let src = "compo Bad\n  let s = 1 + \"not a number\"\n\n";
    let path = fixture(src);
    let text = std::fs::read_to_string(&path).expect("read");
    let diags = FluxLsp::new().diagnostics_with_types(&path, &text, true);
    let json = serde_json::to_string(&diags).expect("serialize");
    assert!(
        json.contains("\"source\":\"type\""),
        "JSON must carry the type source: {json}"
    );
    let back: Vec<LspDiagnostic> = serde_json::from_str(&json).expect("deserialize");
    assert_eq!(back, diags);
}

// FLUX-027 integration smoke test: the `definition` handler resolves a usage
// to its declaration span using the pure provider, over the real
// `LanguageServer` trait path.
#[tokio::test]
async fn definition_resolves_usage_to_declaration_span() {
    use async_lsp::lsp_types::{Position, TextDocumentPositionParams};

    let mut server = FluxLsp::new();
    let uri: Url = "file:///counter.flux".parse().expect("uri");
    let text = "compo Counter\n  Button(text: \"tap\")\n  Counter()\n".to_owned();
    let _ = server.did_open(DidOpenTextDocumentParams {
        text_document: TextDocumentItem {
            uri: uri.clone(),
            language_id: "flux".to_owned(),
            version: 1,
            text: text.clone(),
        },
    });

    // Cursor on the `Counter()` usage (line 2, column 2).
    let resp = server
        .definition(GotoDefinitionParams {
            text_document_position_params: TextDocumentPositionParams {
                text_document: async_lsp::lsp_types::TextDocumentIdentifier { uri: uri.clone() },
                position: Position {
                    line: 2,
                    character: 2,
                },
            },
            work_done_progress_params: Default::default(),
            partial_result_params: Default::default(),
        })
        .await
        .expect("definition ok");
    let GotoDefinitionResponse::Scalar(loc) = resp.expect("some definition") else {
        panic!("expected scalar location");
    };
    // Declaration `Counter` starts at byte 6 (0-based) → line 0, col 6.
    assert_eq!(loc.range.start.line, 0);
    assert_eq!(loc.range.start.character, 6);
}

#[test]
fn apply_range_edit_inserts_within_line() {
    // Insert " world" at the end of line 0 ("compo Ok" -> "compo Ok world").
    let range = async_lsp::lsp_types::Range {
        start: async_lsp::lsp_types::Position {
            line: 0,
            character: 8,
        },
        end: async_lsp::lsp_types::Position {
            line: 0,
            character: 8,
        },
    };
    let out = crate::util::apply_range_edit(
        "compo Ok\n",
        range,
        " world",
        crate::util::PositionUnit::Utf16Units,
    )
    .expect("edit applies");
    assert_eq!(out, "compo Ok world\n");
}

#[test]
fn apply_range_edit_replaces_span_across_lines() {
    // Replace "Ok\n  Text" (lines 0-1) with "Bad\n  Button".
    let range = async_lsp::lsp_types::Range {
        start: async_lsp::lsp_types::Position {
            line: 0,
            character: 6,
        },
        end: async_lsp::lsp_types::Position {
            line: 1,
            character: 6,
        },
    };
    let out = crate::util::apply_range_edit(
        "compo Ok\n  Text(text: \"hi\")\n",
        range,
        "Bad\n  Button",
        crate::util::PositionUnit::Utf16Units,
    )
    .expect("edit applies");
    assert_eq!(out, "compo Bad\n  Button(text: \"hi\")\n");
}

#[test]
fn did_change_folds_incremental_edit_into_document_cache() {
    use async_lsp::lsp_types::{
        DidChangeTextDocumentParams, TextDocumentContentChangeEvent,
        VersionedTextDocumentIdentifier,
    };
    let mut server = FluxLsp::new();
    let uri: Url = "file:///edit.flux".parse().expect("uri");
    // Seed via didOpen.
    let _ = server.did_open(DidOpenTextDocumentParams {
        text_document: TextDocumentItem {
            uri: uri.clone(),
            language_id: "flux".to_owned(),
            version: 1,
            text: "compo Ok\n  Text(text: \"hi\")\n".to_owned(),
        },
    });
    // Incremental edit: change `Ok` -> `Bad` at line 0, col 6..8.
    let range = async_lsp::lsp_types::Range {
        start: async_lsp::lsp_types::Position {
            line: 0,
            character: 6,
        },
        end: async_lsp::lsp_types::Position {
            line: 0,
            character: 8,
        },
    };
    let _ = server.did_change(DidChangeTextDocumentParams {
        text_document: VersionedTextDocumentIdentifier {
            uri: uri.clone(),
            version: 2,
        },
        content_changes: vec![TextDocumentContentChangeEvent {
            range: Some(range),
            range_length: None,
            text: "Bad".to_owned(),
        }],
    });
    let cached = server
        .documents
        .lock()
        .expect("documents mutex poisoned")
        .get(&uri)
        .cloned()
        .expect("document cached");
    assert_eq!(cached, "compo Bad\n  Text(text: \"hi\")\n");
}

/// Regression: an incremental edit whose range cannot be mapped onto the
/// cached document must **not** clobber the buffer with the replacement
/// fragment. Before the fix, the `else` arm did `*text = change.text` —
/// for an incremental edit that string is only the replacement, so the
/// document would silently shrink to a few bytes. This test feeds an
/// out-of-range edit and asserts the document is left untouched.
#[test]
fn did_change_ignores_unmappable_incremental_edit() {
    use async_lsp::lsp_types::{
        DidChangeTextDocumentParams, TextDocumentContentChangeEvent,
        VersionedTextDocumentIdentifier,
    };
    let mut server = FluxLsp::new();
    let uri: Url = "file:///unmappable.flux".parse().expect("uri");
    let original = "compo Ok\n  Text(text: \"hi\")\n";
    let _ = server.did_open(DidOpenTextDocumentParams {
        text_document: TextDocumentItem {
            uri: uri.clone(),
            language_id: "flux".to_owned(),
            version: 1,
            text: original.to_owned(),
        },
    });
    // A range far past the end of the buffer — `apply_range_edit` returns
    // None, which previously triggered the truncating fallback.
    let bad_range = async_lsp::lsp_types::Range {
        start: async_lsp::lsp_types::Position {
            line: 99,
            character: 0,
        },
        end: async_lsp::lsp_types::Position {
            line: 99,
            character: 5,
        },
    };
    let _ = server.did_change(DidChangeTextDocumentParams {
        text_document: VersionedTextDocumentIdentifier {
            uri: uri.clone(),
            version: 2,
        },
        content_changes: vec![TextDocumentContentChangeEvent {
            range: Some(bad_range),
            range_length: None,
            text: "REPLACEMENT".to_owned(),
        }],
    });
    let cached = server
        .documents
        .lock()
        .expect("documents mutex poisoned")
        .get(&uri)
        .cloned()
        .expect("document cached");
    assert_eq!(
        cached, original,
        "an unmappable incremental edit must leave the document unchanged, \
             not replace it with the fragment"
    );
}
