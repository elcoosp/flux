//! The `async-lsp` [`LanguageServer`] wiring for [`FluxLsp`]: the LSP
//! lifecycle (`initialize` → `initialized` → … → `shutdown` → `exit`) and
//! the document-sync notifications that keep the open-document cache current
//! and publish diagnostics.
//!
//! Module map (FLUX-088 split): this file owns the lifecycle and sync surface;
//! [`providers`] owns the position-based request handlers (semantic tokens,
//! definition, hover, completion).

mod providers;

use std::ops::ControlFlow;
use std::sync::atomic::Ordering;

use async_lsp::LanguageServer;
use async_lsp::lsp_types::{
    CompletionOptions, CompletionParams, CompletionResponse, Diagnostic,
    DidChangeTextDocumentParams, DidCloseTextDocumentParams, DidOpenTextDocumentParams,
    GotoDefinitionParams, GotoDefinitionResponse, Hover, HoverParams, InitializeParams,
    InitializeResult, InitializedParams, Position, PublishDiagnosticsParams, SemanticTokensParams,
    SemanticTokensResult, ServerCapabilities, ServerInfo, TextDocumentItem,
    TextDocumentSyncCapability, TextDocumentSyncKind,
};

use crate::FluxLsp;
use crate::semantic_tokens;

use async_lsp::lsp_types;

impl LanguageServer for FluxLsp {
    type Error = async_lsp::ResponseError;
    type NotifyResult = ControlFlow<async_lsp::Result<()>>;

    fn initialize(
        &mut self,
        _: InitializeParams,
    ) -> futures::future::BoxFuture<'static, Result<InitializeResult, async_lsp::ResponseError>>
    {
        Box::pin(async {
            Ok(InitializeResult {
                capabilities: ServerCapabilities {
                    // FLUX-027 / audit §9: declare the position-encoding
                    // convention explicitly. Without it LSP clients default to
                    // **UTF-16** code units (per the spec) while every helper
                    // in this crate (`util::position_to_offset`,
                    // `semantic_tokens::line_col_at`) counts **UTF-8 bytes** —
                    // so any non-ASCII character before a position shifts every
                    // diagnostic, hover, goto-def, completion, and semantic
                    // token. Declaring `UTF8` makes the three subsystems agree.
                    position_encoding: Some(
                        async_lsp::lsp_types::PositionEncodingKind::UTF8,
                    ),
                    text_document_sync: Some(TextDocumentSyncCapability::Kind(
                        TextDocumentSyncKind::INCREMENTAL,
                    )),
                    semantic_tokens_provider: Some(
                        async_lsp::lsp_types::SemanticTokensServerCapabilities::SemanticTokensOptions(
                            async_lsp::lsp_types::SemanticTokensOptions {
                                legend: semantic_tokens::legend(),
                                full: Some(async_lsp::lsp_types::SemanticTokensFullOptions::Bool(true)),
                                range: None,
                                ..Default::default()
                            },
                        ),
                    ),
                    // FLUX-027: advertise the three new providers.
                    hover_provider: Some(async_lsp::lsp_types::HoverProviderCapability::Simple(true)),
                    definition_provider: Some(async_lsp::lsp_types::OneOf::Left(true)),
                    completion_provider: Some(CompletionOptions {
                        trigger_characters: Some(vec![
                            ".".to_owned(),
                            "(".to_owned(),
                            ":".to_owned(),
                        ]),
                        ..Default::default()
                    }),
                    ..Default::default()
                },
                server_info: Some(ServerInfo {
                    name: "flux-lsp".to_owned(),
                    version: Some(env!("CARGO_PKG_VERSION").to_owned()),
                }),
            })
        })
    }

    fn shutdown(
        &mut self,
        (): (),
    ) -> futures::future::BoxFuture<'static, Result<(), async_lsp::ResponseError>> {
        // Recorded synchronously — before the response future is ever polled —
        // so a later `exit` sees it however the runtime schedules the response.
        self.shutdown_received.store(true, Ordering::Release);
        Box::pin(async { Ok(()) })
    }

    fn exit(&mut self, (): ()) -> Self::NotifyResult {
        // LSP 3.17 §Lifecycle: `exit` ends the server process, with code 0
        // only when a `shutdown` request preceded it. `Break` stops the main
        // loop (`run_stdio` returns); the `Err` variant surfaces as a
        // non-zero process exit code in `main`. async-lsp's own default is
        // `Continue`, which leaves the process running past every editor
        // teardown — so this override is what makes `exit` mean exit.
        if self.shutdown_received.load(Ordering::Acquire) {
            ControlFlow::Break(Ok(()))
        } else {
            ControlFlow::Break(Err(async_lsp::ResponseError::new(
                async_lsp::ErrorCode::INVALID_REQUEST,
                "`exit` notification received before any `shutdown` request — \
                 the LSP lifecycle requires `shutdown` before `exit`",
            )
            .into()))
        }
    }

    fn initialized(&mut self, _: InitializedParams) -> Self::NotifyResult {
        tracing::info!("flux-lsp initialized");
        ControlFlow::Continue(())
    }

    fn did_open(&mut self, params: DidOpenTextDocumentParams) -> Self::NotifyResult {
        let DidOpenTextDocumentParams {
            text_document: TextDocumentItem { uri, text, .. },
        } = params;

        // Cache the document first; publishing runs on a fresh analysis pass
        // over the same text, and needs to see the same shape did_change does
        // (so `diagnostics_with_types` and `did_change` cannot diverge).
        let Ok(mut docs) = self.documents.lock() else {
            return ControlFlow::Break(Err(async_lsp::ResponseError::new(
                async_lsp::ErrorCode::INTERNAL_ERROR,
                "state mutex poisoned",
            )
            .into()));
        };
        docs.insert(uri.clone(), text.clone());
        drop(docs);

        // Audit fix: did_open originally only inserted into the cache, so a
        // freshly opened file showed no squiggles until the first keystroke —
        // and the FLUX-024 acceptance test missed it because it drove a
        // hand-written stand-in server. It now drives THIS server
        // (`tests/publish_diagnostics.rs`), so an opened document must
        // publish here exactly as the `did_change` path does.
        if let Some(client) = self.client.clone() {
            let uri_for_publish = uri;
            let text_for_analysis = text;
            tokio::spawn(async move {
                let path = std::path::PathBuf::from(uri_for_publish.path());
                let server = FluxLsp::new();
                let diags = server.diagnostics_with_types(&path, &text_for_analysis, true);
                let lsp_diags: Vec<Diagnostic> = diags
                    .iter()
                    .map(|d| FluxLsp::to_lsp_diagnostic_with_text(&text_for_analysis, d))
                    .collect();
                let _ = client.notify::<lsp_types::notification::PublishDiagnostics>(
                    PublishDiagnosticsParams {
                        uri: uri_for_publish,
                        diagnostics: lsp_diags,
                        version: None,
                    },
                );
            });
        }

        ControlFlow::Continue(())
    }

    fn did_change(&mut self, params: DidChangeTextDocumentParams) -> Self::NotifyResult {
        self.did_change(params)
    }

    fn did_close(&mut self, params: DidCloseTextDocumentParams) -> Self::NotifyResult {
        // Audit fix: no did_close handler meant closed documents stayed in
        // `documents`/`versions` forever (unbounded memory growth), and any
        // in-flight debounced diagnostics task kept publishing against a file
        // the client had closed. Remove the entry and publish empty
        // diagnostics per the LSP spec.
        let uri = params.text_document.uri;
        if let Ok(mut docs) = self.documents.lock() {
            docs.remove(&uri);
        }
        if let Ok(mut versions) = self.versions.lock() {
            versions.remove(&uri);
        }
        if let Some(client) = self.client.clone() {
            let _ = client.notify::<lsp_types::notification::PublishDiagnostics>(
                PublishDiagnosticsParams {
                    uri,
                    diagnostics: Vec::new(),
                    version: None,
                },
            );
        }
        ControlFlow::Continue(())
    }

    fn semantic_tokens_full(
        &mut self,
        params: SemanticTokensParams,
    ) -> futures::future::BoxFuture<
        'static,
        Result<Option<SemanticTokensResult>, async_lsp::ResponseError>,
    > {
        // Resolve the text before constructing the future so it owns
        // everything it needs and is `'static` (the trait requires
        // `BoxFuture<'static>`); the highlight pass itself is CPU-bound and
        // runs inside the future.
        let Some(text) = providers::document_text(self, &params.text_document.uri) else {
            return providers::poisoned();
        };
        Box::pin(async move { Ok(Some(providers::semantic_tokens(&text))) })
    }

    fn definition(
        &mut self,
        params: GotoDefinitionParams,
    ) -> futures::future::BoxFuture<
        'static,
        Result<Option<GotoDefinitionResponse>, async_lsp::ResponseError>,
    > {
        let (uri, pos) = position_of(params.text_document_position_params);
        let Some(text) = providers::document_text(self, &uri) else {
            return providers::poisoned();
        };
        Box::pin(async move { Ok(providers::definition(&text, &uri, pos)) })
    }

    fn hover(
        &mut self,
        params: HoverParams,
    ) -> futures::future::BoxFuture<'static, Result<Option<Hover>, async_lsp::ResponseError>> {
        let (uri, pos) = position_of(params.text_document_position_params);
        let Some(text) = providers::document_text(self, &uri) else {
            return providers::poisoned();
        };
        Box::pin(async move { Ok(providers::hover_at(&text, &uri, pos)) })
    }

    fn completion(
        &mut self,
        params: CompletionParams,
    ) -> futures::future::BoxFuture<
        'static,
        Result<Option<CompletionResponse>, async_lsp::ResponseError>,
    > {
        let uri = params.text_document_position.text_document.uri;
        let pos = params.text_document_position.position;
        let Some(text) = providers::document_text(self, &uri) else {
            return providers::poisoned();
        };
        Box::pin(async move { Ok(providers::completion(&text, pos)) })
    }
}

/// Splits a text-document-position parameter into its document URI and the
/// position inside it.
fn position_of(
    params: async_lsp::lsp_types::TextDocumentPositionParams,
) -> (async_lsp::lsp_types::Url, Position) {
    (params.text_document.uri, params.position)
}
