//! The `async-lsp` [`LanguageServer`] wiring for [`FluxLsp`] and the
//! stdio transport entry point.

use std::ops::ControlFlow;

use async_lsp::LanguageServer;
use async_lsp::lsp_types::{
    CompletionOptions, CompletionParams, CompletionResponse, Diagnostic,
    DidChangeTextDocumentParams, DidCloseTextDocumentParams, DidOpenTextDocumentParams,
    GotoDefinitionParams, GotoDefinitionResponse, Hover, HoverParams, InitializeParams,
    InitializeResult, InitializedParams, PublishDiagnosticsParams, SemanticTokensParams,
    SemanticTokensResult, ServerCapabilities, ServerInfo, TextDocumentItem,
    TextDocumentSyncCapability, TextDocumentSyncKind,
};

use crate::FluxLsp;
use crate::completion;
use crate::goto_def;
use crate::hover;
use crate::semantic_tokens;
use crate::util;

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
        _: (),
    ) -> futures::future::BoxFuture<'static, Result<(), async_lsp::ResponseError>> {
        Box::pin(async { Ok(()) })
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
        {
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
            docs.insert(uri.clone(), text.clone());
        }

        // Audit fix: did_open previously only inserted into the cache, so a
        // freshly opened file showed no squiggles until the first keystroke.
        // The acceptance test at `tests/publish_diagnostics.rs` passed only
        // because it drove a hand-written `TestServer` that re-implemented
        // the publishing the real server lacked. Now the real server
        // publishes diagnostics for an opened document, matching the
        // `did_change` path.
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
        // Read the document text out of the cache first so the returned future
        // owns everything it needs and is `'static` (the trait requires
        // `BoxFuture<'static>`). The highlight pass itself is CPU-bound and runs
        // inside the future.
        let uri = params.text_document.uri;
        let text = match self.documents.lock() {
            Ok(docs) => docs.get(&uri).cloned().unwrap_or_default(),
            Err(_) => {
                return Box::pin(async move {
                    Err(async_lsp::ResponseError::new(
                        async_lsp::ErrorCode::INTERNAL_ERROR,
                        "state mutex poisoned",
                    ))
                });
            }
        };
        Box::pin(async move {
            let data = semantic_tokens::tokens_for_text(&text);
            Ok(Some(async_lsp::lsp_types::SemanticTokensResult::Tokens(
                async_lsp::lsp_types::SemanticTokens {
                    result_id: None,
                    data,
                },
            )))
        })
    }

    fn definition(
        &mut self,
        params: GotoDefinitionParams,
    ) -> futures::future::BoxFuture<
        'static,
        Result<Option<GotoDefinitionResponse>, async_lsp::ResponseError>,
    > {
        let uri = params.text_document_position_params.text_document.uri;
        let pos = params.text_document_position_params.position;
        let text = match self.documents.lock() {
            Ok(docs) => docs.get(&uri).cloned().unwrap_or_default(),
            Err(_) => {
                return Box::pin(async move {
                    Err(async_lsp::ResponseError::new(
                        async_lsp::ErrorCode::INTERNAL_ERROR,
                        "state mutex poisoned",
                    ))
                });
            }
        };
        Box::pin(async move {
            let Some(cursor) = util::position_to_offset(&text, pos.line, pos.character) else {
                return Ok(None);
            };
            let Some(ast) = flux_parser::parse(&text, 0, uri.path()).ok() else {
                return Ok(None);
            };
            let Some(span) = goto_def::DefIndex::build(&ast).resolve(&text, cursor) else {
                return Ok(None);
            };
            let range = util::span_to_range(&text, span);
            Ok(Some(GotoDefinitionResponse::Scalar(
                async_lsp::lsp_types::Location { uri, range },
            )))
        })
    }

    fn hover(
        &mut self,
        params: HoverParams,
    ) -> futures::future::BoxFuture<'static, Result<Option<Hover>, async_lsp::ResponseError>> {
        let uri = params.text_document_position_params.text_document.uri;
        let pos = params.text_document_position_params.position;
        let text = match self.documents.lock() {
            Ok(docs) => docs.get(&uri).cloned().unwrap_or_default(),
            Err(_) => {
                return Box::pin(async move {
                    Err(async_lsp::ResponseError::new(
                        async_lsp::ErrorCode::INTERNAL_ERROR,
                        "state mutex poisoned",
                    ))
                });
            }
        };
        Box::pin(async move {
            let Some(cursor) = util::position_to_offset(&text, pos.line, pos.character) else {
                return Ok(None);
            };
            let Ok(ast) = flux_parser::parse(&text, 0, uri.path()) else {
                return Ok(None);
            };
            let Ok(typed) = flux_types::type_check(&ast) else {
                return Ok(None);
            };
            Ok(hover::hover_at(&ast, &typed, &text, cursor))
        })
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
        let text = match self.documents.lock() {
            Ok(docs) => docs.get(&uri).cloned().unwrap_or_default(),
            Err(_) => {
                return Box::pin(async move {
                    Err(async_lsp::ResponseError::new(
                        async_lsp::ErrorCode::INTERNAL_ERROR,
                        "state mutex poisoned",
                    ))
                });
            }
        };
        Box::pin(async move { Ok(completion::completions_at(&text, pos)) })
    }
}
