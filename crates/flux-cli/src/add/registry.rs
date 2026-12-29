//! Registry fetch for `flux add`: stage a real `git` clone of the registry
//! and locate the requested package inside it.
//!
//! The registry is any git repository whose top level holds one directory per
//! package (`<registry>/<pkg>/main.flux` is the entry module — ADR-0061).
//! The clone is a shallow, single-branch checkout (the same shape Cargo's
//! original git registry used), staged under the project's `.build/` scratch
//! directory — a directory both source walks already skip — and removed when
//! the returned [`Staging`] guard drops, on every path.

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, bail};

/// Number of stderr lines surfaced when `git` fails (the tail names the
/// actual transport/URL problem; the head is usually generic banner text).
const STDERR_TAIL_LINES: usize = 5;

/// A staged registry checkout that removes itself when dropped.
///
/// The staging directory lives under `<root>/.build/flux-add-<pid>-<nanos>/`;
/// both `.flux` source walks (`flux-cli/src/sources.rs` and the dev server's
/// `watch/sources.rs`) skip `.build`, so even a crash-leaked staging tree
/// never surfaces as project sources.
pub(crate) struct Staging {
    checkout: PathBuf,
}

impl Staging {
    /// The checkout root (the cloned registry working tree).
    pub(crate) fn checkout(&self) -> &Path {
        &self.checkout
    }

    /// Removes the staging tree (best effort; a leaked tree stays invisible
    /// to the source walks by construction).
    fn remove(&self) {
        if let Err(error) = std::fs::remove_dir_all(&self.checkout) {
            tracing::warn!(
                dir = %self.checkout.display(),
                %error,
                "could not remove the flux add staging checkout"
            );
        }
    }
}

impl Drop for Staging {
    fn drop(&mut self) {
        self.remove();
    }
}

/// Clones `url` (optionally a branch or tag via `--branch`) into a fresh
/// staging directory under `<root>/.build/` and returns the guard that owns it.
///
/// # Errors
///
/// Returns an error when the staging directory cannot be created, or when
/// `git` fails to clone (its stderr tail is surfaced verbatim — the transport
/// error names the real problem: unreachable host, unknown ref, bad URL).
pub(crate) fn stage_checkout(root: &Path, url: &str, pin: Option<&str>) -> anyhow::Result<Staging> {
    let checkout = fresh_staging_dir(root)?;
    let mut args = vec![
        "clone".to_owned(),
        "--depth".to_owned(),
        "1".to_owned(),
        "--single-branch".to_owned(),
    ];
    if let Some(pin) = pin {
        args.push("--branch".to_owned());
        args.push(pin.to_owned());
    }
    args.push(url.to_owned());
    args.push(checkout.display().to_string());

    let output = Command::new("git")
        .args(&args)
        .output()
        .context("spawning `git clone` — is git installed and on PATH?")?;
    if !output.status.success() {
        bail!(
            "could not clone the registry `{url}`{}\n  hint: check the URL, your network, \
             and (with --ref) that the branch or tag exists",
            stderr_tail(&output.stderr)
        );
    }
    Ok(Staging { checkout })
}

/// Locates the package directory inside the checkout.
///
/// # Errors
///
/// Returns an error when the checkout has no `<package>/` directory, or when
/// it has no entry module (`main.flux` or `<package>.flux`) — a registry
/// directory without sources is not an addable package.
pub(crate) fn locate_package(checkout: &Path, package: &str) -> anyhow::Result<PathBuf> {
    let dir = checkout.join(package);
    if !dir.is_dir() {
        bail!(
            "the registry has no package named `{package}` — hint: `flux add` expects one \
             directory per package at the registry's top level, with `main.flux` (or \
             `{package}.flux`) as the entry module"
        );
    }
    let main = dir.join("main.flux");
    if !main.is_file() && !dir.join(format!("{package}.flux")).is_file() {
        bail!(
            "package `{package}` has no entry module — expected {} or {}",
            main.display(),
            dir.join(format!("{package}.flux")).display()
        );
    }
    Ok(dir)
}

/// The full SHA of the checkout's HEAD commit — the pin recorded in
/// `flux.toml`.
///
/// # Errors
///
/// Returns an error when `git rev-parse` fails (a checkout that cannot name
/// its own commit cannot be pinned reproducibly).
pub(crate) fn head_commit(checkout: &Path) -> anyhow::Result<String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(checkout)
        .args(["rev-parse", "HEAD"])
        .output()
        .context("spawning `git rev-parse HEAD`")?;
    if !output.status.success() {
        bail!(
            "could not read the cloned commit SHA{}",
            stderr_tail(&output.stderr)
        );
    }
    let sha = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    if sha.len() != 40 || !sha.chars().all(|c| c.is_ascii_hexdigit()) {
        bail!("`git rev-parse HEAD` returned an unexpected value: {sha}");
    }
    Ok(sha)
}

/// A fresh, uniquely-named staging directory under `<root>/.build/`.
///
/// The name embeds the pid and the wall-clock nanos; `create_dir` fails
/// on the (vanishingly unlikely) collision instead of overwriting, so no
/// concurrent `flux add` can share a checkout.
fn fresh_staging_dir(root: &Path) -> anyhow::Result<PathBuf> {
    let scratch = root.join(".build");
    std::fs::create_dir_all(&scratch).with_context(|| format!("creating {}", scratch.display()))?;
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or_default();
    let dir = scratch.join(format!("flux-add-{}-{nanos}", std::process::id()));
    std::fs::create_dir(&dir).with_context(|| format!("creating {}", dir.display()))?;
    Ok(dir)
}

/// Renders `stderr` as an indented tail of its last non-empty lines.
fn stderr_tail(stderr: &[u8]) -> String {
    let text = String::from_utf8_lossy(stderr);
    let lines: Vec<&str> = text
        .lines()
        .filter(|line| !line.trim().is_empty())
        .collect();
    let start = lines.len().saturating_sub(STDERR_TAIL_LINES);
    lines[start..]
        .iter()
        .fold(String::new(), |acc, line| format!("{acc}\n  git: {line}"))
}
