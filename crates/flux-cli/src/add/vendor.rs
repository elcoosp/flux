//! Vendoring for `flux add`: copy a registry package's `.flux` sources into
//! the project under `packages/<pkg>/`.
//!
//! Only `.flux` files are copied (registry packages ship sources; stray
//! documentation or metadata files stay in the registry). Relative structure
//! is preserved so a package's own subdirectories compile where they landed.
//! Symlinked entries are skipped for the same reason the source walks skip
//! them (a symlink can point anywhere, including outside the project).

use std::fs;
use std::path::Path;

use anyhow::Context;

/// Copies every `.flux` file under `source_dir` into `target_dir`,
/// preserving relative paths. Returns the number of files vendored.
///
/// The caller guarantees `target_dir` does not exist (checked before the
/// registry clone), so the copy cannot overwrite project files.
///
/// # Errors
///
/// Returns an error when any directory cannot be created or any file cannot
/// be read or written.
pub(crate) fn copy_flux_sources(source_dir: &Path, target_dir: &Path) -> anyhow::Result<usize> {
    let mut count = 0;
    copy_into(source_dir, source_dir, target_dir, &mut count).with_context(|| {
        format!(
            "vendoring {} into {}",
            source_dir.display(),
            target_dir.display()
        )
    })?;
    Ok(count)
}

/// Recursive worker: copies `.flux` files from `dir` (whose path relative to
/// `root` is mirrored under `target_dir`).
fn copy_into(root: &Path, dir: &Path, target_dir: &Path, count: &mut usize) -> std::io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        // Skip symlinks entirely (loop + escape guard, mirroring the walks).
        if path.is_symlink() {
            continue;
        }
        if path.is_dir() {
            copy_into(root, &path, target_dir, count)?;
        } else if path.extension().and_then(|e| e.to_str()) == Some("flux") {
            let relative = path.strip_prefix(root).map_err(|error| {
                std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!("{} escapes the package root: {error}", path.display()),
                )
            })?;
            let destination = target_dir.join(relative);
            if let Some(parent) = destination.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::copy(&path, &destination)?;
            *count += 1;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::copy_flux_sources;
    use std::fs;
    use std::path::PathBuf;

    /// A scratch directory tagged by test name, removed on drop scope end.
    fn scratch(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("flux-add-vendor-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("scratch dir");
        dir
    }

    #[test]
    fn copies_only_flux_files_preserving_structure() {
        let source = scratch("copy");
        let target = scratch("copy-target");
        fs::create_dir_all(source.join("nested/deep")).expect("nested dirs");
        fs::write(source.join("main.flux"), "compo A\n  Text(\"a\")").expect("entry");
        fs::write(source.join("nested/extra.flux"), "compo B\n  Text(\"b\")").expect("nested");
        fs::write(source.join("nested/deep/deeper.flux"), "compo C").expect("deep");
        fs::write(source.join("NOTES.md"), "not a source").expect("stray");

        let count = copy_flux_sources(&source, &target).expect("vendoring succeeds");
        assert_eq!(count, 3, "only .flux files are counted");
        assert!(target.join("main.flux").is_file());
        assert!(target.join("nested/extra.flux").is_file());
        assert!(target.join("nested/deep/deeper.flux").is_file());
        assert!(
            !target.join("NOTES.md").exists(),
            "non-flux files stay behind"
        );
        let _ = fs::remove_dir_all(&source);
        let _ = fs::remove_dir_all(&target);
    }

    #[test]
    fn symlinked_sources_are_skipped() {
        let source = scratch("symlink");
        let target = scratch("symlink-target");
        fs::create_dir_all(source.join("real")).expect("real dir");
        fs::write(source.join("real/main.flux"), "compo A").expect("entry");
        #[cfg(unix)]
        std::os::unix::fs::symlink(source.join("real"), source.join("link")).expect("symlink");
        #[cfg(not(unix))]
        fs::write(source.join("link.flux"), "compo X").expect("placeholder");

        let count = copy_flux_sources(&source, &target).expect("vendoring succeeds");
        assert_eq!(count, 1, "the symlinked directory contributes nothing");
        assert!(!target.join("link/main.flux").exists());
        let _ = fs::remove_dir_all(&source);
        let _ = fs::remove_dir_all(&target);
    }

    #[test]
    fn a_missing_source_dir_is_an_error() {
        let base = scratch("missing");
        let missing = base.join("does-not-exist");
        let target = scratch("missing-target");
        assert!(copy_flux_sources(&missing, &target).is_err());
        // Remove only the scratch dirs — never their shared parent.
        let _ = fs::remove_dir_all(&base);
        let _ = fs::remove_dir_all(&target);
    }
}
