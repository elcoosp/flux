//! Project `.flux` source discovery.
//!
//! The recursive, deterministic walk the dev server uses to assemble its
//! initial source snapshot: every `.flux` file under the project root, sorted
//! by path so the assigned [`flux_syntax::FileId`]s are stable across
//! restarts. Symlinked entries and VCS/build/dependency directories are
//! skipped (see the tests for the incidents behind each guard).

use std::path::{Path, PathBuf};

/// Recursively collects every `.flux` source under `root`, sorted by path so the
/// assigned [`flux_syntax::FileId`]s are deterministic across restarts.
pub(crate) fn collect_flux_sources(root: &Path) -> Vec<(PathBuf, String)> {
    let mut out = Vec::new();
    collect_into(root, &mut out);
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

/// Directories that never contain user `.flux` sources and are walked past
/// regardless of a project's layout. Ported from `flux-cli/src/sources.rs`.
const SKIP_DIRS: &[&str] = &[".git", "target", "node_modules", "platforms", ".build"];

fn collect_into(dir: &Path, out: &mut Vec<(PathBuf, String)>) {
    // Round-21 fix: guard identical to `flux-cli/src/sources.rs`. The walk
    // previously followed symlinked directories, so a directory symlinked to
    // one of its ancestors (or to itself) recursed until the process stack
    // limit and aborted the dev server at startup; walking `.git` / `target` /
    // `node_modules` / `platforms` also burned startup time and could surface
    // unrelated `.flux` files from VCS internals, build output or dependency
    // trees as project sources.
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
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
            collect_into(&path, out);
        } else if super::is_flux_source(&path) {
            match std::fs::read_to_string(&path) {
                Ok(source) => out.push((path, source)),
                Err(error) => {
                    tracing::warn!(path = %path.display(), %error, "cannot read source file");
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Creates a fresh scratch project directory with two real sources.
    fn scratch_root(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("flux-watch-walk-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("scratch dir");
        std::fs::write(dir.join("main.flux"), "compo Hello\n  Text(\"hi\")\n")
            .expect("write source");
        std::fs::create_dir_all(dir.join("nested")).expect("nested dir");
        std::fs::write(
            dir.join("nested/inner.flux"),
            "compo Inner\n  Text(\"in\")\n",
        )
        .expect("write inner source");
        dir
    }

    #[test]
    fn symlink_loop_does_not_hang_or_crash_the_source_walk() {
        // Round-21 fix: `collect_into` followed symlinked directories, so a
        // directory symlink pointing at an ancestor (or at itself) recursed
        // toward the stack limit at startup, and a symlink pointing at a real
        // sibling made the same source file collected twice (once per path) —
        // the devserver then lowered it under two FileIds. The walk must skip
        // symlinked entries entirely and terminate promptly.
        let root = scratch_root("loop");
        // Loop shapes: a directory symlinked to its own ancestor and to itself.
        std::os::unix::fs::symlink(&root, root.join("loop")).expect("ancestor symlink loop");
        std::os::unix::fs::symlink(root.join("nested"), root.join("nested/self"))
            .expect("self symlink loop");
        // A symlink to a REAL directory holding a .flux file: pre-fix this
        // collected `nested/inner.flux` a second time as `mirror/inner.flux`.
        std::os::unix::fs::symlink(root.join("nested"), root.join("mirror"))
            .expect("dir symlink to real dir");
        // A symlinked .flux FILE: pre-fix this collected `main.flux` twice.
        std::os::unix::fs::symlink(root.join("main.flux"), root.join("alias.flux"))
            .expect("file symlink");

        let started = std::time::Instant::now();
        let sources = collect_flux_sources(&root);
        // Recursion guard (timeout-ish): a fix-less walk on a platform without
        // a path-length backstop never gets here; a prompt return proves the
        // walk did not chase the loops unboundedly.
        assert!(
            started.elapsed() < std::time::Duration::from_secs(10),
            "source walk must terminate promptly with symlink loops present"
        );
        let paths: Vec<PathBuf> = sources.iter().map(|(p, _)| p.clone()).collect();
        assert_eq!(
            paths,
            vec![root.join("main.flux"), root.join("nested/inner.flux")],
            "real sources are collected exactly once; symlinked entries are skipped"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn walk_skips_vcs_build_and_dependency_directories() {
        // Round-21 fix: the walk descended into `.git` / `target` /
        // `node_modules` / `platforms`, burning startup time and surfacing
        // unrelated `.flux` files from build output or dependencies.
        let root = scratch_root("skip");
        for dir in [".git", "target", "node_modules", "platforms"] {
            std::fs::create_dir_all(root.join(dir)).expect("noise dir");
            std::fs::write(
                root.join(dir).join("stray.flux"),
                format!("compo Stray{dir}\n  Text(\"s\")\n"),
            )
            .expect("write stray source");
        }
        let sources = collect_flux_sources(&root);
        let paths: Vec<PathBuf> = sources.iter().map(|(p, _)| p.clone()).collect();
        assert_eq!(
            paths,
            vec![root.join("main.flux"), root.join("nested/inner.flux")],
            "only user sources are collected; SKIP_DIRS entries are walked past"
        );
        let _ = std::fs::remove_dir_all(&root);
    }
}
