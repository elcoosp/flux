//! Source-snapshot bookkeeping: the watched-file registry, the monotonic
//! file-id allocator and the source map shipped in the `Init` frame.
//!
//! Split out of the former 1813-line `pipeline.rs` (FLUX-088).

use std::path::Path;

use flux_syntax::FileId;

use super::Pipeline;
use super::tree::display_path;

impl Pipeline {
    /// Assigns (or reuses) the dense [`FileId`] for `path`.
    pub(crate) fn file_id_for(&mut self, path: &Path) -> FileId {
        if let Some(id) = self.file_ids.get(path) {
            return *id;
        }
        // Round-21 fix: allocate monotonically. `FileId::from(self.file_ids
        // .len() as u32)` handed out an id that could still be live — after
        // `remove_file` shrank the map, the next new file reused a removed
        // id's successor and `sources.insert` silently overwrote another
        // file's snapshot under the shared id. The counter never reuses.
        let id = FileId::from(self.next_file_id);
        self.next_file_id += 1;
        self.file_ids.insert(path.to_path_buf(), id);
        id
    }

    /// Reverse-looks up the [`FileId`] for `path`, if the path is currently
    /// registered in the source map.
    pub(crate) fn file_id_for_path(&self, path: &Path) -> Option<FileId> {
        self.file_ids.get(path).copied()
    }

    /// Records a source snapshot for `path`, replacing any previous snapshot.
    pub fn set_source(&mut self, path: &Path, source: String) {
        let id = self.file_id_for(path);
        self.sources.insert(id, (path.to_path_buf(), source));
    }

    /// Removes the source for `file_id` (audit P2.2): when a `.flux` file is
    /// deleted, its components must not linger in the next compile. Drops the
    /// file's entry from the source snapshot, the path→id map, and the
    /// incremental-lower cache so a subsequent `compile` ships only the
    /// surviving files' components.
    ///
    /// The retained last-good tree is left intact — it is rebuilt naturally on
    /// the next successful `compile`.
    pub fn remove_file(&mut self, file_id: FileId) {
        // Remove from the source snapshot, keyed by FileId.
        if let Some((path, _)) = self.sources.remove(&file_id) {
            // Remove the path→id reverse mapping.
            self.file_ids.remove(&path);
        }
        // Drop the per-file incremental-lower cache so the deleted file is not
        // reused on a recompile.
        self.file_cache.remove(&file_id);
    }

    /// The `(FileId, path)` source map shipped in the `Init` frame.
    pub(super) fn source_map(&self) -> Vec<(FileId, String)> {
        self.sources
            .iter()
            .map(|(id, (path, _))| (*id, display_path(&self.root, path)))
            .collect()
    }
}
