//! FLUX-088 slice gate: the two oversized `flux-devserver` files are split
//! into single-responsibility modules.
//!
//! Plan (docs/issues/FLUX-088-split-oversized-files.md, Solution): "split each
//! file into single-responsibility modules (no `mod.rs` — AGENTS.md §2.1)"
//! with AGENTS.md §1.2 "No files longer than 300 lines." as the cap the
//! FLUX-087 gate enforces. The allowlist header pins the flip side: "Do NOT
//! add new paths here to silence the gate — fix the file instead."
//!
//! This gate pins the slice's acceptance criterion end to end:
//! 1. each split file is back under the 300-line cap;
//! 2. neither is (or becomes) an active `ci-size-gate.allowlist` escape
//!    hatch — the fix is the split, not the allowlist;
//! 3. behavior is unchanged through the real seams — a full `DevServer` boot
//!    still serves assets under the path-guard contract (400 on traversal,
//!    200 + file body on a real asset) and still compiles a collected source
//!    tree through the pipeline/watch boot path.

use std::io::{Read, Write};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use flux_devserver::{DevServer, RunningServer, ServerConfig};

fn repo_root() -> PathBuf {
    let mut p = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    p.push("..");
    p.push("..");
    p
}

fn devserver_src(name: &str) -> PathBuf {
    let mut p = repo_root();
    p.push("crates");
    p.push("flux-devserver");
    p.push("src");
    p.join(name)
}

fn allowlist_path() -> PathBuf {
    repo_root().join("scripts").join("ci-size-gate.allowlist")
}

/// The FLUX-088 files this slice split; every one must sit under the same
/// 300-line cap the FLUX-087 gate enforces on every other non-allowlisted file.
const SPLIT_FILES: &[(&str, &str)] = &[
    ("assets.rs", "assets/guard.rs"),
    ("watch.rs", "watch/sources.rs"),
    (
        "pipeline.rs",
        "pipeline/{compile,lower,dispatch,frames,queries,sources}.rs",
    ),
];

#[test]
fn split_devserver_files_are_under_the_300_line_cap() {
    for (file, modules) in SPLIT_FILES {
        let text = std::fs::read_to_string(devserver_src(file))
            .unwrap_or_else(|e| panic!("{file} must exist in the flux-devserver crate: {e}"));
        let lines = text.lines().count();
        assert!(
            lines <= 300,
            "FLUX-088 gate: src/{file} still has {lines} lines (cap 300) — \
             split it into {modules} single-responsibility modules"
        );
    }
}

/// FLUX-088: "Adding an entry requires justification in the PR." These files
/// were never allowlisted — they grew past the cap after the seed, so the fix
/// is the split. The gate fails if anyone ever silences them via the allowlist.
#[test]
fn split_devserver_files_are_not_allowlisted() {
    let text = std::fs::read_to_string(allowlist_path()).expect("allowlist must exist");
    for (file, _) in SPLIT_FILES {
        let entry = format!("crates/flux-devserver/src/{file}");
        let active = text
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty() && !line.starts_with('#'))
            .any(|line| line == entry);
        assert!(
            !active,
            "FLUX-088 gate: {entry} is exempt in scripts/ci-size-gate.allowlist — \
             fix the file (split it) instead of allowlisting it"
        );
    }
}

/// A unique scratch project root with one real asset and one `.flux` source
/// (the crate has no `tempfile` dev-dependency).
fn scratch_root(tag: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or_default();
    let dir = std::env::temp_dir().join(format!("flux-split-gate-{tag}-{nanos}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("scratch dir");
    std::fs::write(dir.join("main.flux"), "compo Hello\n  Text(\"hi\")\n").expect("source");
    std::fs::write(dir.join("logo.txt"), "fake-asset-bytes").expect("asset");
    dir
}

async fn start(root: &Path) -> RunningServer {
    let config = ServerConfig::new(root)
        .with_ws_addr("127.0.0.1:0".parse::<SocketAddr>().expect("addr"))
        .with_http_addr("127.0.0.1:0".parse::<SocketAddr>().expect("addr"))
        .with_debounce(Duration::from_millis(20));
    DevServer::start(config).await.expect("server starts")
}

/// Minimal blocking HTTP/1.1 GET (the crate has no HTTP client dependency).
fn http_get(url: &str) -> Option<String> {
    let rest = url.strip_prefix("http://")?;
    let (authority, path) = rest.split_once('/')?;
    let mut stream = std::net::TcpStream::connect(authority).ok()?;
    stream.set_read_timeout(Some(Duration::from_secs(5))).ok()?;
    write!(
        stream,
        "GET /{path} HTTP/1.1\r\nHost: {authority}\r\nConnection: close\r\n\r\n"
    )
    .ok()?;
    // `read_to_string` returns a timeout error once the server has finished
    // writing and gone quiet; the bytes read so far are still the response.
    let mut raw = Vec::new();
    let _ = stream.read_to_end(&mut raw);
    Some(String::from_utf8_lossy(&raw).into_owned())
}

/// The `assets` split keeps the HTTP asset edge and its path-guard contract
/// intact end to end: a real asset is served with its file body, and a
/// traversal request is still rejected with 400 before any filesystem read.
#[tokio::test]
async fn assets_split_keeps_serve_and_guard_contract() {
    let root = scratch_root("assets");
    let server = start(&root).await;
    let base = format!("http://{}", server.http_addr());

    let url = format!("{base}/assets/logo.txt");
    let body = tokio::task::spawn_blocking(move || http_get(&url))
        .await
        .expect("fetch task")
        .expect("asset fetch");
    assert!(
        body.starts_with("HTTP/1.1 200") && body.contains("fake-asset-bytes"),
        "real asset must be served with its file body, got: {body}"
    );

    let url = format!("{base}/assets/{}", "..%2Fmain.flux");
    let escaped = tokio::task::spawn_blocking(move || http_get(&url))
        .await
        .expect("fetch task")
        .expect("traversal fetch");
    assert!(
        escaped.starts_with("HTTP/1.1 400"),
        "path-escape request must be rejected by the guard, got: {escaped}"
    );

    server.shutdown();
}

/// The `watch` split keeps the pipeline boot path working end to end: the
/// server collects the project's sources through the split
/// `watch/sources.rs` walker and compiles the tree at startup.
#[tokio::test]
async fn watch_split_keeps_pipeline_boot_and_tree() {
    let root = scratch_root("watch");
    let server = start(&root).await;
    assert!(server.has_tree(), "boot compile must produce a view tree");
    server.shutdown();
}
