//! Source-snapshot and file-id lifecycle coverage for [`Pipeline`], moved
//! verbatim from the former in-file `mod tests` of the 1813-line `pipeline.rs`
//! (FLUX-088 slice 7).

use super::*;

use flux_types::ModuleLoader;

#[test]
fn use_resolves_module_from_package_root_on_disk() {
    use flux_types::type_check_with_loader;
    use std::sync::Arc;

    let dir = std::env::temp_dir().join(format!("flux_use_test_{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    std::fs::write(
        dir.join("theme.flux"),
        "compo Button(label: String)\n  Text(label)\n",
    )
    .expect("write theme.flux");
    let entry = "use theme\n\ncompo Main()\n  Button(label: \"hi\")\n";

    // Mirror the dev server's package-root loader: `<root>/<name>.flux`.
    let root = dir.clone();
    let loader: ModuleLoader = Arc::new(move |name: &str| {
        let direct = root.join(format!("{name}.flux"));
        if direct.is_file() {
            return std::fs::read_to_string(&direct).ok();
        }
        let nested = root.join(name).join("main.flux");
        if nested.is_file() {
            return std::fs::read_to_string(&nested).ok();
        }
        None
    });

    let ast = flux_parser::parse(entry, 0, "main").expect("entry parses");
    let typed = type_check_with_loader(&ast, Some(loader));
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        typed.is_ok(),
        "use theme should resolve theme.flux from the package root: {:?}",
        typed.err()
    );
}

#[test]
fn new_file_after_remove_file_never_reuses_a_live_file_id() {
    // Round-21 fix (FileId reuse): `file_id_for` allocated
    // `file_ids.len()`, so after `remove_file` shrank the map the next new
    // file took over a STILL-LIVE file's id and `sources.insert` silently
    // replaced that file's source snapshot. Monotonic allocation keeps the
    // surviving file's entry intact.
    let path_a = Path::new("/tmp/project/a.flux");
    let path_b = Path::new("/tmp/project/b.flux");
    let path_c = Path::new("/tmp/project/c.flux");
    let mut pipeline = Pipeline::new("/tmp/project", false);
    pipeline.set_source(path_a, "compo A\n  Text(\"a\")\n".to_owned());
    pipeline.set_source(path_b, "compo B\n  Text(\"b\")\n".to_owned());
    pipeline.compile().expect("initial compile succeeds");

    // Delete `a`, then add `c`. Under len()-allocation `c` would receive
    // `b`'s live id and overwrite `b`'s snapshot.
    let file_id_a = *pipeline.file_ids.get(path_a).expect("file A registered");
    pipeline.remove_file(file_id_a);
    pipeline.set_source(path_c, "compo C\n  Text(\"c\")\n".to_owned());
    pipeline
        .compile()
        .expect("recompile with the new file succeeds");

    let sources = pipeline.compiled_sources();
    let paths: Vec<_> = sources.iter().map(|(p, _, _)| p.clone()).collect();
    assert_eq!(
        paths.len(),
        2,
        "no live source may be silently overwritten by a new file"
    );
    assert!(
        paths.contains(&path_b.to_path_buf()),
        "b's source must survive c's arrival, got {paths:?}"
    );
    assert!(
        paths.contains(&path_c.to_path_buf()),
        "the new file must be tracked, got {paths:?}"
    );

    // The id space never reuses: c's id is strictly beyond every id handed
    // out before the removal.
    let id_b = *pipeline.file_ids.get(path_b).expect("file B registered");
    let id_c = *pipeline.file_ids.get(path_c).expect("file C registered");
    assert!(
        id_c > id_b,
        "monotonic allocation: c's id {} must exceed b's {}",
        id_c,
        id_b
    );
}

#[test]
fn removed_file_drops_its_components_on_recompile() {
    // Audit P2.2: deleting a .flux file must remove its components so they
    // do not linger in the next compiled tree.
    let path_a = Path::new("/tmp/project/a.flux");
    let path_b = Path::new("/tmp/project/b.flux");
    let mut pipeline = Pipeline::new("/tmp/project", false);
    pipeline.set_source(path_a, "compo A\n  Text(\"a\")\n".to_owned());
    pipeline.set_source(path_b, "compo B\n  Text(\"b\")\n".to_owned());
    pipeline.compile().expect("initial compile succeeds");
    assert_eq!(pipeline.compiled_sources().len(), 2);

    // Remove file B from the pipeline (simulating deletion).
    let file_id_b = *pipeline.file_ids.get(path_b).expect("file B registered");
    pipeline.remove_file(file_id_b);

    // Recompile: only A's components should reach the codegen store.
    pipeline
        .compile()
        .expect("recompile after deletion succeeds");
    let sources = pipeline.compiled_sources();
    assert_eq!(
        sources.len(),
        1,
        "only surviving file reaches codegen store"
    );
    assert_eq!(
        sources[0].0,
        Path::new("/tmp/project/a.flux"),
        "surviving source is file A"
    );
}
