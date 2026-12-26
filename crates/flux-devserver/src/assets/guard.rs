//! Asset path-resolution and header-derivation helpers.
//!
//! Pure (non-HTTP) helpers the asset router delegates to: the project-root
//! traversal guard (`resolve`), the strong `ETag` derivation and the
//! extension → MIME mapping.

use std::path::{Component, Path, PathBuf};
use std::time::UNIX_EPOCH;

/// Result of resolving an asset path: either resolved to a path within root,
/// or rejected (path escapes root or contains `..`/absolute components).
pub(super) fn resolve(root: &Path, path: &str) -> Option<PathBuf> {
    let candidate = Path::new(path);
    if candidate
        .components()
        .any(|c| !matches!(c, Component::Normal(_)))
    {
        return None;
    }
    let joined = root.join(candidate);

    // Audit P2.4: canonicalize and re-verify the prefix AFTER resolution so
    // symlinks inside the project root cannot escape it. If canonicalization
    // fails (file doesn't exist), fall back to the joined path — the server
    // will return 404 when it tries to read a non-existent file.
    if let Ok(canonical_path) = joined.canonicalize() {
        let canonical_root = root.canonicalize().ok()?;
        if !canonical_path.starts_with(&canonical_root) {
            return None;
        }
        return Some(canonical_path);
    }
    Some(joined)
}

/// Derives a strong `ETag` from the file's length and modification time.
///
/// The result is wrapped in double quotes per RFC 7232 and contains only ASCII
/// hex digits plus the surrounding quotes, so it is always a valid header value.
pub(super) fn compute_etag(metadata: &std::fs::Metadata) -> String {
    let len = metadata.len();
    let modified = metadata
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok());
    match modified {
        Some(duration) => format!("\"{len:x}-{:x}\"", duration.as_nanos()),
        None => format!("\"{len:x}\""),
    }
}

/// Maps a file extension to a MIME type, defaulting to `application/octet-stream`.
pub(super) fn content_type(path: &Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()) {
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("svg") => "image/svg+xml",
        Some("json") => "application/json",
        Some("ttf") => "font/ttf",
        Some("otf") => "font/otf",
        Some("woff2") => "font/woff2",
        Some("flux" | "txt") => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    /// Returns a fresh, unique temporary directory for guard tests.
    fn temp_guard_dir() -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir =
            std::env::temp_dir().join(format!("flux-asset-guard-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("test fixture dir must be creatable");
        dir
    }

    #[test]
    fn traversal_is_rejected() {
        assert!(resolve(Path::new("/tmp/project"), "../secrets.txt").is_none());
    }

    #[test]
    fn nested_asset_resolves_under_root() {
        // `resolve` now canonicalizes, so the root must exist on disk.
        let dir = temp_guard_dir();
        std::fs::create_dir_all(dir.join("img")).expect("create img subdir");
        std::fs::write(dir.join("img/logo.png"), b"").expect("create logo.png");
        // Canonicalize the expected path too — on macOS `/var` → `/private/var`.
        let expected = dir
            .join("img/logo.png")
            .canonicalize()
            .expect("canonicalize");
        assert_eq!(resolve(&dir, "img/logo.png"), Some(expected));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn symlink_escape_is_rejected() {
        // Audit P2.4: a symlink inside the project root that points outside
        // it must be rejected after canonicalization.
        let dir = temp_guard_dir();
        let target =
            std::env::temp_dir().join(format!("flux-symlink-target-{}", std::process::id()));
        std::fs::write(&target, b"secret").expect("write target");
        #[cfg(unix)]
        std::os::unix::fs::symlink(&target, dir.join("escape")).expect("symlink creation");
        #[cfg(not(unix))]
        panic!("symlink test requires unix");
        assert!(
            resolve(&dir, "escape").is_none(),
            "symlink pointing outside root must be rejected"
        );
        let _ = std::fs::remove_file(&target);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn content_type_is_derived_from_extension() {
        assert_eq!(content_type(Path::new("a/logo.png")), "image/png");
        assert_eq!(
            content_type(Path::new("a/blob.bin")),
            "application/octet-stream"
        );
    }
}
