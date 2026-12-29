//! Source gathering shared by `flux build` and `flux doc` (FLUX-022).
//!
//! Recursively collects every `.flux` file under a root so the `FileId`
//! assignment downstream is deterministic (sorted by path).

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, bail};

/// Recursively collects every `.flux` source under `root`, sorted by path.
///
/// # Errors
///
/// Returns an error when `root` cannot be read, or when it contains no `.flux`
/// sources at all (a project with nothing to compile is a user mistake).
pub(crate) fn gather(root: &Path) -> anyhow::Result<Vec<(PathBuf, String)>> {
    let mut out = Vec::new();
    collect_into(root, &mut out)
        .with_context(|| format!("reading .flux sources from {}", root.display()))?;
    out.sort_by(|a, b| a.0.cmp(&b.0));
    if out.is_empty() {
        bail!(
            "no .flux sources found under {} — hint: add a .flux entry component",
            root.display()
        );
    }
    Ok(out)
}

/// Directories that never contain user `.flux` sources and are walked past
/// regardless of a project's layout. Prevents `flux build` / `flux doc` from
/// recursing into VCS internals, build output, or package-manager trees.
const SKIP_DIRS: &[&str] = &[".git", "target", "node_modules", "platforms", ".build"];

/// Walks `dir`, appending every `.flux` file's path and contents to `out`.
///
/// Audit fix: skip directories reached through a symlink and the standard
/// noise dirs. A symlink loop (a directory symlinked to one of its ancestors)
/// previously made this recursive walk hit the process stack limit and abort
/// `flux build` / `flux doc`; walking `.git` / `target` / `node_modules` also
/// burned time and could surface unrelated `.flux` files from dependencies.
fn collect_into(dir: &Path, out: &mut Vec<(PathBuf, String)>) -> std::io::Result<()> {
    if !dir.is_dir() {
        return Ok(());
    }
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        // `path.is_symlink()` checks the entry itself; use it to prevent
        // following a directory symlink into a loop.
        if path.is_symlink() {
            continue;
        }
        if path.is_dir() {
            let skip = path
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| SKIP_DIRS.contains(&n));
            if skip {
                continue;
            }
            collect_into(&path, out)?;
        } else if path.extension().and_then(|e| e.to_str()) == Some("flux") {
            // FLUX-034 component-test fixtures (`<stem>.test.flux`) are the
            // `flux test` surface, not app sources. If one leaked into the app
            // build's gather, a fixture sharing the root component name would
            // resolve both entry-file writes to the same name and its codegen
            // would silently overwrite the app's (Audit T-404's
            // silent-overwrite class) — the shipped app would be the fixture.
            let is_test_fixture = path
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.ends_with(".test.flux"));
            if is_test_fixture {
                continue;
            }
            match fs::read_to_string(&path) {
                Ok(source) => out.push((path, source)),
                Err(error) => {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        format!("cannot read source file {}: {}", path.display(), error),
                    ));
                }
            }
        }
    }
    Ok(())
}
