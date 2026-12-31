//! Shared in-memory transport harness for the `flux-lsp` integration tests.
//!
//! It boots the REAL server stack — [`flux_lsp::server_service`], the exact
//! service [`flux_lsp::run_stdio`] drives over stdin/stdout — on one end of a
//! tokio in-memory duplex, and an editor main loop on the other. Every
//! integration test drives the production wiring this way; none of them
//! hand-writes a server, which is how the original FLUX-024 acceptance test
//! came to assert a publishing path the real server did not implement.

use std::ops::ControlFlow;
use std::time::Duration;

use async_lsp::lsp_types::{
    Diagnostic, DidOpenTextDocumentParams, InitializeParams, TextDocumentItem, Url,
};
use async_lsp::{LanguageServer, MainLoop, ServerSocket, router::Router};
use futures::AsyncReadExt;
use futures::channel::mpsc;
use tokio::task::JoinHandle;
use tokio_util::compat::TokioAsyncReadCompatExt;

/// In-memory loopback buffer (matches async-lsp's own `unit_test.rs`).
pub const MEMORY_CHANNEL_SIZE: usize = 64 << 10;

/// Ceiling for a server loop to finish after `exit` — a loop that ignores the
/// notification never finishes at all, so any bounded wait exposes it.
pub const EXIT_DEADLINE: Duration = Duration::from_secs(10);

/// The URI every fixture document is opened under.
pub const FIXTURE_URI: &str = "file:///broken.flux";

/// A running real server over the loopback, plus the editor's socket to it.
pub struct Session {
    /// The server main loop's task; it resolves only when the loop ends.
    pub server: JoinHandle<async_lsp::Result<()>>,
    /// The editor-side socket for requests and notifications to the server.
    pub editor: ServerSocket,
    /// Every `window/publishDiagnostics` the server pushed, in arrival order.
    pub published: mpsc::UnboundedReceiver<(Url, Vec<Diagnostic>)>,
}

/// Editor-side router: records each inbound `publishDiagnostics` for assertion.
fn editor_router(
    tx: mpsc::UnboundedSender<(Url, Vec<Diagnostic>)>,
) -> Router<mpsc::UnboundedSender<(Url, Vec<Diagnostic>)>> {
    let mut router = Router::new(tx);
    router.notification::<async_lsp::lsp_types::notification::PublishDiagnostics>(|tx, params| {
        let _ = tx.unbounded_send((params.uri, params.diagnostics));
        ControlFlow::Continue(())
    });
    router
}

/// Boots the real server stack and an editor over an in-memory duplex. The
/// LSP handshake is deliberately NOT performed, so tests can pin behaviour
/// before `initialize`; most want [`handshake`] instead.
pub fn boot() -> Session {
    let (server_main, _server_handle) = MainLoop::new_server(flux_lsp::server_service);
    let (published_tx, published) = mpsc::unbounded();
    let (editor_main, editor) = MainLoop::new_client(|_| editor_router(published_tx));

    let (server_stream, editor_stream) = tokio::io::duplex(MEMORY_CHANNEL_SIZE);
    let (server_rx, server_tx) = server_stream.compat().split();
    // The loop's outcome is the observable under test for the lifecycle
    // tests (`Ok` after shutdown → exit, `Err` otherwise), so it is returned
    // untouched rather than unwrapped here.
    let server = tokio::spawn(async move { server_main.run_buffered(server_rx, server_tx).await });
    let (editor_rx, editor_tx) = editor_stream.compat().split();
    let _editor_task = tokio::spawn(async move {
        editor_main
            .run_buffered(editor_rx, editor_tx)
            .await
            .expect("editor main loop runs");
    });

    Session {
        server,
        editor,
        published,
    }
}

/// Boots the server and completes `initialize` → `initialized`, returning the
/// session and the `InitializeResult` the real server answered with.
pub async fn handshake() -> (Session, async_lsp::lsp_types::InitializeResult) {
    let mut session = boot();
    let result = session
        .editor
        .initialize(InitializeParams::default())
        .await
        .expect("initialize succeeds");
    session
        .editor
        .initialized(async_lsp::lsp_types::InitializedParams {})
        .expect("initialized notification is sent");
    (session, result)
}

/// Opens `text` as the fixture document and returns its URI.
pub fn open_document(editor: &mut ServerSocket, text: &str) -> Url {
    let uri: Url = FIXTURE_URI.parse().expect("fixture URI parses");
    let _ = editor.notify::<async_lsp::lsp_types::notification::DidOpenTextDocument>(
        DidOpenTextDocumentParams {
            text_document: TextDocumentItem {
                uri: uri.clone(),
                language_id: "flux".to_owned(),
                version: 1,
                text: text.to_owned(),
            },
        },
    );
    uri
}
