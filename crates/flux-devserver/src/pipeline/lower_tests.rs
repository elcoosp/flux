//! Module-loader resolution coverage for [`Pipeline::compile`], covering the
//! vendored-package lookup the package-manager milestone adds (roadmap §9
//! Phase 7): `use <pkg>` must resolve `<root>/packages/<pkg>/main.flux` after
//! the root-level candidates, and must keep rejecting unsafe names.

use super::*;

/// Creates a scratch project root with an entry that `use`s `deck`.
fn scratch_root(tag: &str, vendored: Option<&str>) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("flux-lower-loader-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("scratch dir");
    std::fs::write(
        dir.join("main.flux"),
        "use deck\n\ncompo Hello()\n  Deck()\n",
    )
    .expect("write main.flux");
    if let Some(source) = vendored {
        std::fs::create_dir_all(dir.join("packages/deck")).expect("vendored dir");
        std::fs::write(dir.join("packages/deck/main.flux"), source).expect("write vendored");
    }
    dir
}

/// Compiles the scratch project, returning the pipeline's error diagnostic.
fn compile_scratch(root: &std::path::Path) -> Result<Compiled, crate::Diagnostic> {
    let mut pipeline = Pipeline::new(root, false);
    for (path, source) in crate::watch::collect_flux_sources(root) {
        pipeline.set_source(&path, source);
    }
    pipeline.compile()
}

#[test]
fn use_resolves_a_vendored_package_entry_module() {
    let root = scratch_root("vendored", Some("compo Deck()\n  Text(\"from package\")\n"));
    let compiled = compile_scratch(&root).expect("vendored `use deck` resolves and compiles");
    assert!(matches!(compiled, Compiled::Init(_)));
    let _ = std::fs::remove_dir_all(&root);
}

/// Root-level modules keep precedence over same-named vendored packages.
/// Root-level modules keep precedence over same-named vendored packages.
#[test]
fn root_level_module_wins_over_same_named_vendored_package() {
    let root = scratch_root(
        "precedence",
        Some("compo Deck()\n  Text(\"from package\")\n"),
    );
    // A root-level `deck.flux` shadows the vendored copy.
    std::fs::write(
        root.join("deck.flux"),
        "compo Deck()\n  Text(\"root level\")\n",
    )
    .expect("write root deck.flux");
    let pipeline = Pipeline::new(&root, false);
    let resolved = pipeline.module_loader()("deck").expect("the root-level module resolves");
    assert!(
        resolved.contains("root level"),
        "root-level deck.flux wins; the vendored copy must not be consulted: {resolved}"
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn use_of_a_missing_package_fails_the_compile() {
    let root = scratch_root("missing", None);
    let diagnostic = compile_scratch(&root).expect_err("no `deck` module exists");
    assert!(
        diagnostic.message.contains("cannot resolve module"),
        "actionable unresolved-module error: {}",
        diagnostic.message
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn loader_rejects_unsafe_module_names_before_touching_the_filesystem() {
    let root = scratch_root("unsafe", Some("compo Deck()\n  Text(\"x\")\n"));
    let pipeline = Pipeline::new(&root, false);
    let loader = pipeline.module_loader();
    for evil in ["../evil", "/etc/passwd", "a/b", "a.b", ""] {
        assert!(
            loader(evil).is_none(),
            "unsafe module name {evil:?} must not resolve"
        );
    }
    assert!(
        !root.join("evil.flux").exists(),
        "no file was read through a traversal name"
    );
    let _ = std::fs::remove_dir_all(&root);
}
