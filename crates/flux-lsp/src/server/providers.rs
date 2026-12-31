//! The position-based LSP request handlers behind [`FluxLsp`]'s
//! [`LanguageServer`](async_lsp::LanguageServer) impl: semantic tokens,
//! go-to-definition, hover, and completion.
//!
//! Split out of `server.rs` (FLUX-088 300-line cap) when the lifecycle
//! methods grew. Each handler is a plain function borrowing its inputs, so the
//! trait methods own the data in a `'static` future and call into it. The one prelude
//! they all share — reading the document text out of the URI-keyed cache —
//! lives here too, so the four handlers cannot diverge in how they resolve it.

use async_lsp::lsp_types::{
    CompletionResponse, GotoDefinitionResponse, Hover, Position, SemanticTokens,
    SemanticTokensResult, Url,
};
use async_lsp::{ResponseError, lsp_types};
use futures::future::BoxFuture;

use crate::FluxLsp;
use crate::util::PositionUnit;
use crate::{completion, goto_def, hover, semantic_tokens, util};

/// The document cache lock name reported when it is poisoned.
const DOCUMENTS_LOCK: &str = "documents";

/// Reads the open document for `uri` out of the cache; `None` only when the
/// cache lock is poisoned.
pub(super) fn document_text(server: &FluxLsp, uri: &Url) -> Option<String> {
    server
        .documents
        .lock()
        .ok()
        .map(|docs| docs.get(uri).cloned().unwrap_or_default())
}

/// The `'static` future every request handler returns when the document cache
/// lock is poisoned (`INTERNAL_ERROR`, matching every other poisoned-lock
/// site in the server).
pub(super) fn poisoned<T: Send + 'static>() -> BoxFuture<'static, Result<T, ResponseError>> {
    Box::pin(async move {
        Err(ResponseError::new(
            async_lsp::ErrorCode::INTERNAL_ERROR,
            format!("{DOCUMENTS_LOCK} mutex poisoned"),
        ))
    })
}

/// Computes the full semantic-token data for `text`.
pub(super) fn semantic_tokens(text: &str, unit: PositionUnit) -> SemanticTokensResult {
    SemanticTokensResult::Tokens(SemanticTokens {
        result_id: None,
        data: semantic_tokens::tokens_for_text(text, unit),
    })
}

/// Resolves the declaration `pos` points at; `None` when the cursor is not on
/// a resolvable usage or the document does not parse.
pub(super) fn definition(
    text: &str,
    uri: &Url,
    pos: Position,
    unit: PositionUnit,
) -> Option<GotoDefinitionResponse> {
    let cursor = util::position_to_offset(text, pos.line, pos.character, unit)?;
    let ast = flux_parser::parse(text, 0, uri.path()).ok()?;
    let span = goto_def::DefIndex::build(&ast).resolve(text, cursor)?;
    Some(GotoDefinitionResponse::Scalar(lsp_types::Location {
        uri: uri.clone(),
        range: util::span_to_range(text, span, unit),
    }))
}

/// Renders the hover for the symbol at `pos`; `None` when there is nothing to
/// show or the document does not type-check.
pub(super) fn hover_at(text: &str, uri: &Url, pos: Position, unit: PositionUnit) -> Option<Hover> {
    let cursor = util::position_to_offset(text, pos.line, pos.character, unit)?;
    let ast = flux_parser::parse(text, 0, uri.path()).ok()?;
    let typed = flux_types::type_check(&ast).ok()?;
    hover::hover_at(&ast, &typed, text, cursor, unit)
}

/// Builds the completion list for `pos` in `text`.
pub(super) fn completion(text: &str, pos: Position) -> Option<CompletionResponse> {
    completion::completions_at(text, pos)
}
