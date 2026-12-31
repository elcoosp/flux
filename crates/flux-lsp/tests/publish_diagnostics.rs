//! FLUX-024 integration tests: the REAL Flux language-server stack
//! (`flux_lsp::server_service` — the one `run_stdio` drives) over an
//! in-memory loopback transport.
//!
//! Acceptance (the FLUX-024 testing decision): send `initialize` → `didOpen`
//! a `.flux` fixture with a parse error → assert the server pushes
//! `window/publishDiagnostics` carrying the expected `Range`. The original
//! version of this file spawned a hand-written `TestServer` that
//! re-implemented `initialize`/`didOpen` itself, so it kept passing while the
//! real server lacked the publishing path — and never ran the production
//! main loop to completion, which is why nothing noticed the loop ignored
//! `exit`. The lifecycle half is therefore pinned here too: `shutdown` →
//! `exit` must end the loop cleanly and `exit` without `shutdown` with an
//! error. The process-level exit codes are pinned in `stdio_binary.rs`.

mod common;

use std::time::Duration;

use async_lsp::LanguageServer;
use async_lsp::lsp_types::notification::{DidChangeTextDocument, Exit};
use async_lsp::lsp_types::{
    DidChangeTextDocumentParams, Position, Range, TextDocumentContentChangeEvent,
    TextDocumentSyncCapability, TextDocumentSyncKind, VersionedTextDocumentIdentifier,
};
use common::{EXIT_DEADLINE, open_document};
use futures::StreamExt;

/// Ceiling for the server's asynchronous `didOpen` analysis to publish.
const PUBLISH_DEADLINE: Duration = Duration::from_secs(10);

/// Window the debounced `didChange` burst must publish within: the server's
/// 50 ms debounce plus generous transport margin.
const DEBOUNCE_SETTLE: Duration = Duration::from_millis(600);

/// A fixture whose parse error sits on line 3, column 1 (0-based 2:0).
const BROKEN: &str = "compo Broken\n  if true {\n";

#[tokio::test]
async fn did_open_publishes_diagnostics_for_parse_error() {
    let (mut session, _initialize) = common::handshake().await;
    let uri = open_document(&mut session.editor, BROKEN);

    let (published_uri, published) =
        tokio::time::timeout(PUBLISH_DEADLINE, session.published.next())
            .await
            .expect("the real server publishes after didOpen")
            .expect("editor channel stays open");

    assert_eq!(published_uri, uri, "diagnostics for the wrong URI");
    assert_eq!(published.len(), 1, "expected exactly one diagnostic");
    // The error is on line 3, column 1 → 0-based line 2, column 0.
    assert_eq!(published[0].range.start.line, 2);
    assert_eq!(published[0].range.start.character, 0);
}

/// FLUX-029 acceptance (Testing Decisions): "Send `didOpen` then two
/// `didChange`s within the debounce window; assert only one
/// `publishDiagnostics` lands after the window, at the correct span."
///
/// `did_open` publishes immediately (`version: None`); every `did_change`
/// schedules a publish 50 ms out that a newer edit on the same URI
/// supersedes. Two edits inside the window must therefore coalesce into
/// exactly one publish carrying the final span — a publish per keystroke
/// (or none at all) is the regression this pins.
#[tokio::test]
async fn did_change_burst_within_debounce_window_publishes_once() {
    let (mut session, _initialize) = common::handshake().await;
    let uri = open_document(&mut session.editor, BROKEN);

    // didOpen publishes immediately, before the burst.
    let (open_uri, _open_diags) = tokio::time::timeout(PUBLISH_DEADLINE, session.published.next())
        .await
        .expect("didOpen publishes diagnostics")
        .expect("editor channel stays open");
    assert_eq!(open_uri, uri, "diagnostics for the wrong URI");

    // Two incremental edits inside the debounce window: `Broken` -> `V1` ->
    // `V2`. Only the compo name changes, so the parse error stays at
    // 0-based line 2, column 0 throughout.
    let edit = |version: i32, end_character: u32, text: &'static str| DidChangeTextDocumentParams {
        text_document: VersionedTextDocumentIdentifier {
            uri: uri.clone(),
            version,
        },
        content_changes: vec![TextDocumentContentChangeEvent {
            range: Some(Range {
                start: Position {
                    line: 0,
                    character: 6,
                },
                end: Position {
                    line: 0,
                    character: end_character,
                },
            }),
            range_length: None,
            text: text.to_owned(),
        }],
    };
    // Sent back-to-back over the loopback, well inside the 50 ms window.
    session
        .editor
        .notify::<DidChangeTextDocument>(edit(2, 12, "V1"))
        .expect("first didChange is sent");
    session
        .editor
        .notify::<DidChangeTextDocument>(edit(3, 8, "V2"))
        .expect("second didChange is sent");

    // The coalesced publish lands within the settle window.
    let (changed_uri, changed) = tokio::time::timeout(DEBOUNCE_SETTLE, session.published.next())
        .await
        .expect("the debounced burst publishes exactly once")
        .expect("editor channel stays open");
    assert_eq!(changed_uri, uri, "diagnostics for the wrong URI");
    assert_eq!(changed.len(), 1, "expected exactly one diagnostic");
    assert_eq!(changed[0].range.start.line, 2);
    assert_eq!(changed[0].range.start.character, 0);

    // ...and nothing else arrives: a second (stale) publish after the
    // window would mean the burst did not coalesce.
    tokio::time::sleep(DEBOUNCE_SETTLE).await;
    let extra = tokio::time::timeout(DEBOUNCE_SETTLE, session.published.next()).await;
    assert!(extra.is_err(), "no publish may follow the coalesced one");
}

#[tokio::test]
async fn initialize_advertises_incremental_sync_over_the_real_transport() {
    let (_session, initialize) = common::handshake().await;

    let sync = initialize.capabilities.text_document_sync;
    assert_eq!(
        sync,
        Some(TextDocumentSyncCapability::Kind(
            TextDocumentSyncKind::INCREMENTAL
        ))
    );
}

#[tokio::test]
async fn requests_before_initialize_are_rejected_as_not_initialized() {
    // LSP 3.17 §Lifecycle: a server must answer `ServerNotInitialized` to any
    // request received before `initialize` — provided by the async-lsp
    // lifecycle middleware, which `server_service` must therefore layer.
    let mut session = common::boot();

    let reply = session.editor.shutdown(()).await;

    let code = match reply {
        Err(async_lsp::Error::Response(error)) => error.code,
        other => panic!("expected a response error before initialize, got {other:?}"),
    };
    assert_eq!(code, async_lsp::ErrorCode::SERVER_NOT_INITIALIZED);
}

#[tokio::test]
async fn exit_after_shutdown_finishes_the_server_loop_cleanly() {
    let (mut session, _initialize) = common::handshake().await;
    session
        .editor
        .shutdown(())
        .await
        .expect("shutdown succeeds");

    session
        .editor
        .notify::<Exit>(())
        .expect("exit notification is sent");

    let outcome = tokio::time::timeout(EXIT_DEADLINE, session.server)
        .await
        .expect("the server loop must finish after exit");
    assert!(outcome.expect("server task joins").is_ok());
}

#[tokio::test]
async fn exit_without_shutdown_finishes_the_server_loop_with_an_error() {
    let (session, _initialize) = common::handshake().await;

    session
        .editor
        .notify::<Exit>(())
        .expect("exit notification is sent");

    let outcome = tokio::time::timeout(EXIT_DEADLINE, session.server)
        .await
        .expect("the server loop must finish after exit");
    assert!(
        outcome.expect("server task joins").is_err(),
        "LSP 3.17 §Lifecycle: `exit` before `shutdown` is an error exit"
    );
}
