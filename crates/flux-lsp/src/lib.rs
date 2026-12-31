//! `flux-lsp` — the Flux language server (FLUX-024, PRD-O user stories 1–3).
//!
//! This crate is the canonical home for every LSP feature (diagnostics,
//! go-to-definition, hover, completion, semantic tokens — FLUX-025..029). It
//! is built on [`async_lsp`] over a tokio runtime and **reuses the compiler**
//! (`flux-parser` / `flux-types` / `flux-ir`): it never re-implements
//! analysis, so the LSP and the CLI/DevTools never disagree on a diagnostic
//! (PRD-S's rustc-grade shape).
//!
//! The transport surface is deliberately small: [`server_service`] builds the
//! language-server stack (the async-lsp lifecycle middleware over a router
//! bound to a fresh [`FluxLsp`]), and [`run_stdio`] drives that stack over
//! the process's stdin/stdout — the transport the VS Code extension
//! (FLUX-026) spawns. Tests drive [`server_service`] over an in-memory
//! transport so they exercise exactly the stack the binary runs, never a
//! hand-written stand-in.

#![forbid(unsafe_code)]
#![warn(
    missing_docs,
    missing_debug_implementations,
    rust_2018_idioms,
    unreachable_pub
)]

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32};

use async_lsp::lsp_types::Url;
use async_lsp::server::Lifecycle;
use async_lsp::{
    ClientSocket, MainLoop,
    router::Router,
    stdio::{PipeStdin, PipeStdout},
};

mod completion;
mod goto_def;
mod hover;
mod semantic_tokens;
mod util;

/// One LSP-shaped diagnostic, reusing the shape `flux-cli`'s `mod lsp` emits
/// (`line`/`character`/`length`/`severity`/`message`/`source`) so the CLI JSON
/// and the LSP `Diagnostic` never diverge.
///
/// `Serialize`/`Deserialize` are derived so the `flux lsp` CLI subcommand emits
/// the exact same JSON the language server would, keeping the contract stable
/// for the VS Code extension (FLUX-026) and any non-LSP consumer.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LspDiagnostic {
    /// 1-based line of the diagnostic's start.
    pub line: u32,
    /// 1-based character (column) of the diagnostic's start.
    pub character: u32,
    /// Length in characters of the underlined span.
    pub length: u32,
    /// Severity: always `1` (Error) for compiler diagnostics.
    pub severity: u8,
    /// The human-readable message.
    pub message: String,
    /// Which compiler phase produced the diagnostic (`parse` / `type`).
    pub source: String,
}

/// State for the Flux language server: an in-memory document cache keyed by URI.
///
/// Per PRD-O the server is per-open-document; cross-file project analysis is a
/// later concern (FLUX-029 extends this with incremental `didChange`). The
/// optional `client` socket is used to publish `window/publishDiagnostics` after
/// an incremental edit is debounced (see [`Self::did_change`]).
#[derive(Debug, Default)]
pub struct FluxLsp {
    /// Open documents keyed by their `file://` URI string.
    documents: std::sync::Mutex<std::collections::HashMap<Url, String>>,
    /// The editor client socket, if the server was started with one (stdio
    /// transport via [`run_stdio`]). `None` in unit tests that construct the
    /// server directly — publishing becomes a no-op.
    client: Option<ClientSocket>,
    /// Monotonic per-URI version counter used to cancel stale debounced
    /// re-analyses: a newer `didChange` for the same URI supersedes an older
    /// pending one.
    versions: std::sync::Mutex<std::collections::HashMap<Url, Arc<AtomicU32>>>,
    /// Whether a `shutdown` request has been received. The LSP lifecycle
    /// (3.17 §Lifecycle) makes this the sole decider of the process exit
    /// code: `exit` after `shutdown` is success, `exit` without it is not.
    shutdown_received: AtomicBool,
    /// The position unit negotiated with the client at `initialize` (LSP 3.17
    /// §Position Encoding); UTF-16 code units until a client offers UTF-8.
    position_unit: util::PositionUnit,
}

impl FluxLsp {
    /// Creates a new, empty server state (no editor client — publishing is a
    /// no-op). Used by unit tests and non-LSP consumers.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a server bound to an editor `client` socket so it can push
    /// `window/publishDiagnostics` after debounced incremental re-analysis.
    #[must_use]
    pub fn with_client(client: ClientSocket) -> Self {
        Self {
            client: Some(client),
            ..Self::default()
        }
    }

    /// Debounced re-analysis delay after an incremental edit (FLUX-029).
    ///
    /// 50 ms matches the dev-server's watch-debounce (`ServerConfig`) so the
    /// editor and the hot-reload loop re-compile on the same cadence.
    const DEBOUNCE_MS: u64 = 50;
}

mod diagnostics;
mod server;

#[cfg(test)]
mod tests;

/// Builds the Flux language-server service stack: async-lsp's lifecycle
/// middleware around a [`Router`] dispatching to a [`FluxLsp`] bound to
/// `client`.
///
/// The lifecycle middleware is what makes the stack spec-compliant: requests
/// before `initialize` are answered with `ServerNotInitialized`, a second
/// `initialize` and anything after `shutdown` with `InvalidRequest`, and the
/// `exit` notification ends the main loop. [`run_stdio`] drives exactly this
/// stack; tests drive it over an in-memory transport, so the binary and its
/// tests can never diverge on a hand-copied wiring.
///
/// # Examples
///
/// Drive the stack the binary runs over an in-memory transport:
///
/// ```
/// use async_lsp::lsp_types::{InitializeParams, TextDocumentSyncCapability, TextDocumentSyncKind};
/// use async_lsp::{LanguageServer, MainLoop, router::Router};
/// use futures::{AsyncReadExt, StreamExt};
/// use tokio_util::compat::TokioAsyncReadCompatExt;
///
/// # async fn demo() -> Result<(), Box<dyn std::error::Error>> {
/// let (server, _socket) = MainLoop::new_server(flux_lsp::server_service);
/// let (editor, mut requests) = MainLoop::new_client(|_| Router::new(()));
/// let (server_side, editor_side) = tokio::io::duplex(64 << 10);
/// let (server_rx, server_tx) = server_side.compat().split();
/// let (editor_rx, editor_tx) = editor_side.compat().split();
/// tokio::spawn(async move {
///     let _ = server.run_buffered(server_rx, server_tx).await;
/// });
/// tokio::spawn(async move {
///     let _ = editor.run_buffered(editor_rx, editor_tx).await;
/// });
///
/// let result = requests.initialize(InitializeParams::default()).await?;
/// let sync = result.capabilities.text_document_sync;
/// assert_eq!(
///     sync,
///     Some(TextDocumentSyncCapability::Kind(TextDocumentSyncKind::INCREMENTAL))
/// );
/// # Ok(())
/// # }
/// ```
#[must_use]
pub fn server_service(client: ClientSocket) -> Lifecycle<Router<FluxLsp>> {
    Lifecycle::new(Router::from_language_server(FluxLsp::with_client(client)))
}

/// Runs the `flux-lsp` server over a tokio stdio transport (stdin/stdout).
///
/// Uses `async-lsp`'s `tokio` stdio helpers so reads/writes never spawn
/// blocking threads (per the crate's documented caveats). The loop ends when
/// the client sends `exit` or closes stdin; the exit-code contract is the
/// LSP's — see [`FluxLsp`]'s `shutdown`/`exit` handling.
///
/// # Errors
///
/// Propagates any error from the `async-lsp` main loop: `exit` arriving
/// before any `shutdown` request (LSP 3.17 §Lifecycle), a transport failure,
/// or stdin reaching end-of-file without an `exit` notification.
pub async fn run_stdio() -> async_lsp::Result<()> {
    let (main_loop, _client_socket) = MainLoop::new_server(server_service);
    let stdin = PipeStdin::lock_tokio()?;
    let stdout = PipeStdout::lock_tokio()?;
    main_loop.run_buffered(stdin, stdout).await
}

/// Re-export so callers (and `flux-cli`) can build a path from a URI without
/// depending on `lsp_types` directly.
#[must_use]
pub fn uri_to_path(uri: &Url) -> Option<PathBuf> {
    uri.to_file_path().ok()
}
