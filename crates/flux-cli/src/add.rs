//! `flux add <pkg>` — vendor a package from a Flux package registry
//! (roadmap §9 Phase 7: "even a minimal registry + `flux add <pkg>` unlocks a
//! community stdlib the core team doesn't have to build alone").
//!
//! The flow, all through real seams: validate the package name, resolve the
//! registry URL (flag > `[registry] url` in `flux.toml`), clone the registry
//! with a real `git` subprocess, vendor the package's `.flux` sources under
//! `<root>/packages/<pkg>/`, record the dependency pinned to the cloned commit
//! under `[dependencies]` in `flux.toml`. The dev server and `flux build`
//! compile vendored packages and the pipeline's module loader resolves
//! `use <pkg>` from the vendored entry module.
//!
//! A registry is a git repository whose top level holds one directory per
//! package (`<registry>/<pkg>/main.flux` is the entry module). The design is
//! recorded in ADR-0061; version resolution, lockfiles and transitive
//! dependencies are later slices of the same roadmap row.

mod manifest;
mod registry;
mod vendor;

use std::fs;
use std::path::Path;

use anyhow::{Context, bail};

/// The vendored-package directory name under the project root.
const PACKAGES_DIR: &str = "packages";

/// Runs `flux add <package> [--registry <url>] [--ref <name>] [--root <path>]`.
///
/// # Errors
///
/// Returns an error when the package name is not a safe identifier, when
/// `root` is not a flux project (no `flux.toml`), when no registry is
/// configured, when the package is already present, when `git` cannot clone
/// the registry, or when the registry checkout has no such package.
pub(crate) fn run(
    package: &str,
    root: &Path,
    registry: Option<&str>,
    pin: Option<&str>,
) -> anyhow::Result<()> {
    validate_package_name(package)?;
    let config_path = root.join("flux.toml");
    if !config_path.is_file() {
        bail!(
            "not a flux project root: {} is missing — hint: run `flux init <name>` first, \
             or pass --root <path> pointing at an existing project",
            config_path.display()
        );
    }
    let config = fs::read_to_string(&config_path)
        .with_context(|| format!("reading {}", config_path.display()))?;

    let url = match registry {
        Some(url) => url.to_owned(),
        None => manifest::registry_url(&config)?.ok_or_else(|| {
            anyhow::anyhow!(
                "no registry configured — pass --registry <url> or set `[registry] url` \
                 in {} (a git repository holding one directory per package)",
                config_path.display()
            )
        })?,
    };
    ensure_not_present(package, root, &config)?;

    // The checkout stages under `<root>/.build/` — a directory both source
    // walks (`flux-cli` and the dev server) already skip, so a staging tree
    // leaked by a crash can never surface as project sources. The guard
    // removes it on drop, on every path.
    let staging = registry::stage_checkout(root, &url, pin)?;
    let source_dir = registry::locate_package(staging.checkout(), package)?;
    let commit = registry::head_commit(staging.checkout())?;
    let file_count =
        vendor::copy_flux_sources(&source_dir, &root.join(PACKAGES_DIR).join(package))?;

    let updated = manifest::record_dependency(&config, package, &commit)?;
    fs::write(&config_path, updated)
        .with_context(|| format!("writing {}", config_path.display()))?;
    drop(staging);

    println!(
        "added package `{package}` (pinned {})\n  vendored {file_count} file(s) under {}\n  recorded `{package} = \"{commit}\"` in {}",
        &commit[..12],
        root.join(PACKAGES_DIR).join(package).display(),
        config_path.display()
    );
    tracing::info!(package, %commit, registry = %url, "package added");
    Ok(())
}

/// Validates that `package` is a single safe identifier.
///
/// The same predicate the pipeline's module loader applies to `use` names
/// (`flux_types::is_safe_module_name`), which forbids separators, traversal
/// and absolute paths — a package name becomes a filesystem directory under
/// `packages/` and the `use <package>` module name, so a crafted name
/// (`../evil`, `a/b`, `a.b`) must never reach either seam.
fn validate_package_name(package: &str) -> anyhow::Result<()> {
    if flux_types::is_safe_module_name(package) {
        return Ok(());
    }
    bail!(
        "invalid package name `{package}` — use a single identifier made of letters, \
         digits and `_` (it becomes the directory packages/{package}/ and the \
         `use {package}` module name)"
    );
}

/// Refuses to run when the package is already declared or vendored.
fn ensure_not_present(package: &str, root: &Path, config: &str) -> anyhow::Result<()> {
    if manifest::declares_dependency(config, package)? {
        bail!(
            "package `{package}` is already declared under [dependencies] in flux.toml — \
             remove that line to re-add it"
        );
    }
    let vendored = root.join(PACKAGES_DIR).join(package);
    if vendored.exists() {
        bail!(
            "package directory {} already exists — remove it to re-add the package",
            vendored.display()
        );
    }
    Ok(())
}
