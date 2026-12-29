//! Shared fixtures for the `flux add` integration tests: a real local git
//! registry (spawned `git` binary) and a real project root.
//!
//! Registry layout contract (ADR-0061): one directory per package at the
//! repository's top level, `<pkg>/main.flux` as the entry module.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command as StdCommand;

/// The package sources a registry fixture ships (a `Card` leaf component plus
/// a `Deck` component that composes it and a stdlib `Button`).
pub const DECK_PACKAGE: &str = "\
// deck/main.flux — a minimal community-stdlib package.

compo Card(label: String)
    Text(text: label)

compo Deck(title: String)
    state drawn: Int = 0

    Column(gap: 8.0) {
        Text(text: title)
        Card(label: \"Ace of Spades\")
        Button(text: \"Draw\", onPress: fn() { drawn = drawn + 1 })
    }
";

/// The app that consumes the package through `use deck`.
pub const DECK_APP: &str = "\
// main.flux — a Flux app that uses the vendored `deck` package.

use deck

compo Hello
    Deck(title: \"My Deck\")
";

/// A minimal `flux.toml` for a project root (no `[registry]` — the registry
/// is passed explicitly unless the test opts into the config path).
pub fn project_config(extra: &str) -> String {
    format!(
        "[project]\nname = \"deckapp\"\nentry = \"main.flux\"\n\n[dev]\nws_port = 7331\nhttp_port = 7332\n{extra}"
    )
}

/// Runs `git -C <dir> <args>` and panics with stderr when it fails.
pub fn git(dir: &Path, args: &[&str]) {
    let out = StdCommand::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .expect("spawns git");
    assert!(
        out.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// Seeds a real local git registry at `dir` containing the `deck` package and
/// returns its path (a valid `git clone` source URL).
pub fn seed_registry(dir: &Path) -> PathBuf {
    fs::create_dir_all(dir.join("deck")).expect("package dir");
    fs::write(dir.join("deck/main.flux"), DECK_PACKAGE).expect("package source");
    // A non-.flux file: vendoring must copy package sources only.
    fs::write(dir.join("deck/NOTES.md"), "not a flux source").expect("stray file");
    fs::write(dir.join("README.md"), "# registry").expect("registry readme");
    git(dir, &["init", "-q", "-b", "main"]);
    git(dir, &["add", "-A"]);
    git(
        dir,
        &[
            "-c",
            "user.email=test@flux.dev",
            "-c",
            "user.name=test",
            "commit",
            "-qm",
            "seed",
        ],
    );
    dir.to_path_buf()
}

/// Seeds a project root at `dir` whose `flux.toml` carries `extra` verbatim
/// (used to test the `[registry] url` config path).
pub fn seed_project(dir: &Path, extra: &str) -> PathBuf {
    fs::create_dir_all(dir).expect("project dir");
    fs::write(dir.join("flux.toml"), project_config(extra)).expect("config");
    fs::write(dir.join("main.flux"), DECK_APP).expect("app source");
    dir.to_path_buf()
}
