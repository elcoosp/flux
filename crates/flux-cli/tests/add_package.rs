//! Integration tests for `flux add` — the package-manager milestone.
//!
//! Pinned plan row: `docs/roadmaps/flux-roadmap-to-1.0.md` §9 Phase 7, bullet 1
//! — "Package manager for `.flux` components: even a minimal registry +
//! `flux add <pkg>` unlocks a community stdlib the core team doesn't have to
//! build alone."
//!
//! Every test here exercises the REAL seams: a spawned `git` binary clones a
//! real registry checkout, `packages/<pkg>/` holds real vendored sources,
//! `flux.toml` records the pinned dependency, and the real dev-server
//! [`Pipeline`] compiles a project that `use`s the package — its component
//! ships inside the decoded `Init` wire frame. Failure paths live in
//! `add_package_guards.rs`.

use std::fs;
use std::path::{Path, PathBuf};

use common::{seed_project, seed_registry};
use flux_cli::{Command, run};
use flux_devserver::{Compiled, Pipeline};
use flux_ir_serde::Frame;
use tempfile::TempDir;

mod common;

/// The row's acceptance criterion, end-to-end through the real seams.
#[tokio::test]
async fn flux_add_vendors_package_and_pipeline_compiles_app_that_uses_it() {
    let tmp = TempDir::new().expect("temp dir");
    let registry = seed_registry(&tmp.path().join("registry"));
    let project = seed_project(&tmp.path().join("app"), "");

    run(Command::Add {
        package: "deck".to_owned(),
        root: project.clone(),
        registry: Some(registry.display().to_string()),
        pin: None,
    })
    .await
    .expect("flux add succeeds against a real git registry");

    // The package is vendored under `packages/<pkg>/` with real sources.
    let vendored = project.join("packages/deck/main.flux");
    let vendored_text = fs::read_to_string(&vendored).expect("vendored package source");
    assert!(
        vendored_text.contains("compo Deck"),
        "vendored sources carry the package components"
    );
    assert!(
        !project.join("packages/deck/NOTES.md").exists(),
        "non-.flux registry files are not vendored"
    );

    // The dependency is recorded in `flux.toml` pinned to the cloned commit.
    let config = fs::read_to_string(project.join("flux.toml")).expect("config");
    let pin_line = config
        .lines()
        .find(|line| line.starts_with("deck = "))
        .expect("`deck` dependency recorded");
    let pin = pin_line.split('"').nth(1).expect("quoted pin value");
    assert_eq!(pin.len(), 40, "pin is a full git commit SHA: {pin_line}");
    assert!(
        pin.chars().all(|c| c.is_ascii_hexdigit()),
        "pin is hex: {pin_line}"
    );

    // The real pipeline compiles the app that `use`s the package, and the
    // package's component ships in the decoded `Init` wire frame.
    let init = compile_project(&project);
    let names: Vec<&str> = init
        .component_names
        .iter()
        .map(|(_, name)| name.as_str())
        .collect();
    assert!(
        names.contains(&"Deck"),
        "package component Deck is in the wire frame: {names:?}"
    );
    assert!(
        names.contains(&"Card"),
        "package component Card is in the wire frame: {names:?}"
    );
}

/// The `[registry] url` config path (no `--registry` flag).
#[tokio::test]
async fn flux_add_resolves_the_registry_from_flux_toml() {
    let tmp = TempDir::new().expect("temp dir");
    let registry = seed_registry(&tmp.path().join("registry"));
    let project = seed_project(
        &tmp.path().join("app"),
        &format!("\n[registry]\nurl = \"{}\"\n", registry.display()),
    );

    run(Command::Add {
        package: "deck".to_owned(),
        root: project.clone(),
        registry: None,
        pin: None,
    })
    .await
    .expect("registry from flux.toml is used when no flag is passed");

    assert!(project.join("packages/deck/main.flux").is_file());
}

/// `--ref <branch-or-tag>` clones that ref and records its commit.
#[tokio::test]
async fn flux_add_pins_the_requested_ref() {
    let tmp = TempDir::new().expect("temp dir");
    let registry_dir = tmp.path().join("registry");
    seed_registry(&registry_dir);
    common::git(&registry_dir, &["branch", "v1"]);
    let project = seed_project(&tmp.path().join("app"), "");

    run(Command::Add {
        package: "deck".to_owned(),
        root: project.clone(),
        registry: Some(registry_dir.display().to_string()),
        pin: Some("v1".to_owned()),
    })
    .await
    .expect("clones the requested branch");

    let config = fs::read_to_string(project.join("flux.toml")).expect("config");
    let pin_line = config
        .lines()
        .find(|line| line.starts_with("deck = "))
        .expect("pin");
    assert!(pin_line.contains('"'), "pinned SHA recorded: {pin_line}");
    assert!(project.join("packages/deck/main.flux").is_file());
}

/// Walks the project the way the dev server does and compiles it through the
/// real [`Pipeline`], returning the decoded `Init` frame.
///
/// The vendored package file is compiled as its own source (the server's
/// source walk picks up `packages/`), while `use deck` resolves through the
/// pipeline's module loader — both real seams at once.
fn compile_project(root: &Path) -> flux_ir_serde::InitFrame {
    let mut sources = Vec::new();
    collect_flux(root, &mut sources);
    assert!(!sources.is_empty(), "project has sources");

    let mut pipeline = Pipeline::new(root, false);
    for (path, source) in &sources {
        pipeline.set_source(path, source.clone());
    }
    match pipeline.compile() {
        Ok(Compiled::Init(bytes)) => Frame::from_init_bytes(&bytes).expect("decodes as Init"),
        other => panic!("expected a full Init frame, got {other:?}"),
    }
}

/// Recursive `.flux` walk mirroring the dev server's source discovery
/// (sorted by path for deterministic FileIds).
fn collect_flux(dir: &Path, out: &mut Vec<(PathBuf, String)>) {
    let mut entries: Vec<PathBuf> = fs::read_dir(dir)
        .expect("readable dir")
        .filter_map(std::result::Result::ok)
        .map(|entry| entry.path())
        .collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            collect_flux(&path, out);
        } else if path.extension().and_then(|e| e.to_str()) == Some("flux") {
            out.push((
                path.clone(),
                fs::read_to_string(&path).expect("readable source"),
            ));
        }
    }
}
