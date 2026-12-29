//! Failure-path guards for `flux add` (the positive paths live in
//! `add_package.rs`): unknown packages, duplicate dependencies, unsafe
//! package names, and a missing registry must all fail with actionable
//! errors — and never vendor anything on the way down.

use common::{seed_project, seed_registry};
use flux_cli::{Command, run};
use tempfile::TempDir;

mod common;

/// An unknown package surfaces the registry's real absence as an error.
#[tokio::test]
async fn flux_add_refuses_unknown_package() {
    let tmp = TempDir::new().expect("temp dir");
    let registry = seed_registry(&tmp.path().join("registry"));
    let project = seed_project(&tmp.path().join("app"), "");

    let result = run(Command::Add {
        package: "ghost".to_owned(),
        root: project,
        registry: Some(registry.display().to_string()),
        pin: None,
    })
    .await;

    let err = result.expect_err("unknown package must fail");
    let message = err.to_string();
    assert!(
        message.contains("ghost"),
        "names the missing package: {message}"
    );
    assert!(
        !tmp.path().join("app/packages").exists(),
        "nothing vendored on failure"
    );
}

/// A second `flux add` of the same package is refused (idempotence guard).
#[tokio::test]
async fn flux_add_refuses_a_duplicate_dependency() {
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
    .expect("first add succeeds");
    let second = Command::Add {
        package: "deck".to_owned(),
        root: project,
        registry: Some(registry.display().to_string()),
        pin: None,
    };
    let err = run(second).await.expect_err("duplicate add must fail");
    assert!(
        err.to_string().contains("already"),
        "actionable duplicate error: {err}"
    );
}

/// Path traversal in the package name is rejected before any process spawn.
#[tokio::test]
async fn flux_add_rejects_unsafe_package_names() {
    let tmp = TempDir::new().expect("temp dir");
    let registry = seed_registry(&tmp.path().join("registry"));
    let project = seed_project(&tmp.path().join("app"), "");

    for evil in ["../evil", "a/b", "a.b", "", ".hidden"] {
        let result = run(Command::Add {
            package: evil.to_owned(),
            root: project.clone(),
            registry: Some(registry.display().to_string()),
            pin: None,
        })
        .await;
        let err = result.expect_err(&format!("unsafe name {evil:?} must fail"));
        assert!(
            err.to_string().contains("package name"),
            "actionable name error for {evil:?}: {err}"
        );
    }
}

/// With no `--registry` flag and no `[registry] url` in `flux.toml`, the
/// command fails with an actionable hint (there is no implicit network).
#[tokio::test]
async fn flux_add_requires_a_configured_registry() {
    let tmp = TempDir::new().expect("temp dir");
    let project = seed_project(&tmp.path().join("app"), "");

    let err = run(Command::Add {
        package: "deck".to_owned(),
        root: project,
        registry: None,
        pin: None,
    })
    .await
    .expect_err("missing registry must fail");

    let message = err.to_string();
    assert!(
        message.contains("no registry"),
        "actionable registry error: {message}"
    );
    assert!(
        message.contains("--registry"),
        "hints at the flag: {message}"
    );
}
