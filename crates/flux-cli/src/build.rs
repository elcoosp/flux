//! `flux build` — release codegen for iOS or Android (FLUX-022, spec §14.3).
//!
//! Drives [`flux_devserver::Pipeline`] through the lowered IR + AST path, then
//! for every compiled source runs the platform codegen and writes the result
//! under `platforms/<platform>/Generated/`. The generated sources are written
//! FIRST (the spec's primary artifact); only then is the native toolchain
//! invoked as a release gate — a generated app that fails to compile makes
//! `flux build` exit non-zero with an actionable message (AGENTS.md §3.11).
//!
//! Split into single-responsibility modules (FLUX-088): [`codegen`] owns the
//! generated-source emission and [`toolchain`] owns the native-toolchain
//! resolution + release gate; this file is the driver that sequences them.

mod codegen;
#[cfg(test)]
mod tests;
mod toolchain;

use std::path::{Path, PathBuf};

use anyhow::bail;

use crate::Platform;
use crate::sources;

pub(crate) use toolchain::{CommandResolver, resolve_toolchain};

/// The compiled project inputs the emission + toolchain stages consume, in
/// pipeline order: `(source path, lowered IR, type-checked AST)`.
type CompiledSources = Vec<(PathBuf, flux_ir::LoweredIr, flux_parser::Ast)>;

/// Runs release codegen for `platform` over the project rooted at `root`.
///
/// # Errors
///
/// Returns an error when no `.flux` sources are found, when the pipeline fails
/// to compile the project, when a generated source cannot be written, or when
/// the native toolchain is present and the generated app fails to compile.
pub(crate) fn run(platform: Platform, root: &Path) -> anyhow::Result<()> {
    run_with(platform, root, &resolve_toolchain)
}

/// Like [`run`] but injects a [`CommandResolver`] for the native-toolchain
/// spawn, so tests can stub `xcodebuild` / `gradlew` without touching `PATH`.
pub(crate) fn run_with(
    platform: Platform,
    root: &Path,
    resolver: &CommandResolver,
) -> anyhow::Result<()> {
    let compiled = compile_project(root)?;

    // Generated sources are the spec's primary artifact — emit them BEFORE the
    // native gate so a triage engineer always has something to inspect.
    codegen::emit_generated(platform, root, &compiled)?;

    println!(
        "generated {} source(s) under {}",
        compiled.len(),
        root.join("platforms")
            .join(platform.generated_dir_name())
            .join("Generated")
            .display()
    );

    toolchain::invoke_native_toolchain(platform, root, resolver)?;
    Ok(())
}

/// Gathers the `.flux` sources under `root` and compiles them through the real
/// dev-server [`flux_devserver::Pipeline`], returning the lowered IR + AST
/// pairs the codegen stage consumes.
///
/// # Errors
///
/// Returns an error when the project does not compile or produced no sources.
fn compile_project(root: &Path) -> anyhow::Result<CompiledSources> {
    let sources_list = sources::gather(root)?;

    let mut pipeline = flux_devserver::Pipeline::new(root, false);
    for (path, source) in sources_list {
        pipeline.set_source(&path, source);
    }
    if let Err(diag) = pipeline.compile() {
        tracing::error!(message = %diag.message, "compile failed");
        bail!(
            "project at {} does not compile — {}",
            root.display(),
            diag.message
        );
    }

    let compiled = pipeline.compiled_sources();
    if compiled.is_empty() {
        bail!("project compiled but produced no sources to codegen");
    }
    Ok(compiled)
}
