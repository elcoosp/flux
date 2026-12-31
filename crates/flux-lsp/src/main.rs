//! `flux-lsp` binary — the spawnable Flux language server.
//!
//! Consumed by the FLUX-026 VS Code extension (and any LSP client) over stdio.
//! The server loop itself lives in the library crate's [`flux_lsp::run_stdio`];
//! this entry point only owns process-level concerns: logging and the tokio
//! runtime the `async-lsp` loop runs on.

use flux_lsp::run_stdio;

/// Entry point: install tracing and drive the stdio server loop to completion.
///
/// The process exit code follows the LSP 3.17 §Lifecycle contract: `0` when
/// the client sent `shutdown` and then `exit`; non-zero when `exit` arrives
/// without a `shutdown`, when stdin closes without an `exit`, or on any
/// transport failure — so an editor can always tell a clean teardown from an
/// aborted one.
///
/// # Errors
///
/// Propagates any error from the `async-lsp` main loop (`exit` before
/// `shutdown`, transport EOF, malformed JSON-RPC, …).
fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_target(false)
        .init();
    let runtime = tokio::runtime::Runtime::new()?;
    runtime.block_on(run_stdio())?;
    Ok(())
}
