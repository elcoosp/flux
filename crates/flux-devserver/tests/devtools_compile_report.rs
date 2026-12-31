//! FLUX-026 hot-reload status — the DevTools-bridge compile report contract.
//!
//! The VS Code extension's status bar renders `compiling…` → `reloaded ✔` off
//! the dev server's existing `DevTools` frames (no new wire fields, per the row):
//! a `PerfRecord` batch on `:7333` means "the compile triggered by your save
//! succeeded and its patch was shipped". For that reading to be truthful the
//! server must stay SILENT on `:7333` when a save fails to compile: the
//! previous good tree is retained and hosts get an `Error` frame on the patch
//! channel, so re-broadcasting the stale perf records of the last good compile
//! would tell every `DevTools` client (and the status bar) that a reload happened
//! when none did.
//!
//! Every blocking WS interaction runs inside `spawn_blocking` so the
//! current-thread test runtime keeps serving the server tasks (the
//! `auth_token.rs` convention).

use std::fs;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use flux_devserver::{DevServer, ServerConfig};
use flux_ir_serde::{
    EnrichedTelemetryEvent, FRAME_DELTA, FRAME_ERROR, FRAME_INIT, FRAME_TAGGED_TELEMETRY, Frame,
    TaggedTelemetryFrame,
};
use tokio_tungstenite::tungstenite::stream::MaybeTlsStream;
use tokio_tungstenite::tungstenite::{Message, WebSocket, connect};

type Client = WebSocket<MaybeTlsStream<std::net::TcpStream>>;

/// Fixed `DevTools` port for this test (the `debug_bridge/tests.rs` convention:
/// `serve_devtools` binds the configured addr itself, so a `0` port would never
/// be discoverable; unique among the test suites' fixed endpoints).
const DEVTOOLS_TEST_PORT: u16 = 17402;

/// How long the `DevTools` client listens after the host heard about a save.
/// The server routes perf records microseconds after the patch-channel frame,
/// so this window is generous for the positive half and airtight for the
/// negative one.
const REPORT_WINDOW: Duration = Duration::from_millis(600);

/// How long the `DevTools` client listens for the snapshot-on-connect replay.
const REPLAY_WINDOW: Duration = Duration::from_millis(400);

const ORIGINAL_SOURCE: &str = include_str!("../../../examples/counter/main.flux");

fn scratch_root() -> PathBuf {
    let src = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/counter")
        .canonicalize()
        .expect("examples/counter must exist");
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!("flux-compile-report-{nanos}"));
    fs::create_dir_all(&dir).expect("scratch dir");
    for entry in fs::read_dir(&src).expect("read example dir") {
        let entry = entry.expect("example entry");
        if entry.path().is_file() {
            fs::copy(entry.path(), dir.join(entry.file_name())).expect("copy example file");
        }
    }
    dir
}

async fn start(root: &Path) -> flux_devserver::RunningServer {
    let config = ServerConfig::new(root)
        .with_ws_addr("127.0.0.1:0".parse::<SocketAddr>().expect("addr"))
        .with_http_addr("127.0.0.1:0".parse::<SocketAddr>().expect("addr"))
        .with_devtools_port(DEVTOOLS_TEST_PORT);
    DevServer::start(config).await.expect("server starts")
}

/// Runs `body` against `client` on the blocking pool (the sockets are
/// synchronous `tungstenite` clients), handing the client back afterwards.
async fn on_blocking<T, F>(client: Client, body: F) -> (Client, T)
where
    F: FnOnce(&mut Client) -> T + Send + 'static,
    T: Send + 'static,
{
    tokio::task::spawn_blocking(move || {
        let mut client = client;
        let out = body(&mut client);
        (client, out)
    })
    .await
    .expect("blocking ws task")
}

/// Connects a host and completes the `Hello` handshake (`Init` reply).
fn connect_host(ws_addr: SocketAddr) -> Client {
    let (mut socket, _) = connect(format!("ws://{ws_addr}")).expect("patch-channel connect");
    socket
        .send(Message::Binary(
            Frame::hello("ios", "sim-status", &[]).to_bytes().into(),
        ))
        .expect("hello");
    let reply = next_frame(&mut socket).expect("handshake reply");
    assert_eq!(
        reply.get(5).copied(),
        Some(FRAME_INIT),
        "the host must be accepted with an Init frame"
    );
    socket
}

/// Connects a `DevTools` client to the bridge.
fn connect_devtools() -> Client {
    let addr = format!("127.0.0.1:{DEVTOOLS_TEST_PORT}");
    let (socket, _) = connect(format!("ws://{addr}/devtools")).expect("devtools ws connect");
    socket
}

fn set_read_timeout(client: &Client, ms: u64) {
    if let MaybeTlsStream::Plain(stream) = client.get_ref() {
        stream
            .set_read_timeout(Some(Duration::from_millis(ms)))
            .expect("read timeout");
    }
}

fn is_timeout(error: &tokio_tungstenite::tungstenite::Error) -> bool {
    matches!(
        error,
        tokio_tungstenite::tungstenite::Error::Io(e)
            if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut)
    )
}

/// The next binary frame within five seconds.
fn next_frame(client: &mut Client) -> Option<Vec<u8>> {
    let deadline = Instant::now() + Duration::from_secs(5);
    set_read_timeout(client, 50);
    while Instant::now() < deadline {
        match client.read() {
            Ok(Message::Binary(bytes)) => return Some(bytes.to_vec()),
            Ok(_) => {}
            Err(error) if is_timeout(&error) => {}
            Err(_) => return None,
        }
    }
    None
}

/// Every binary frame the `DevTools` client receives during `window`.
fn collect(client: &mut Client, window: Duration) -> Vec<Vec<u8>> {
    let deadline = Instant::now() + window;
    set_read_timeout(client, 20);
    let mut frames = Vec::new();
    while Instant::now() < deadline {
        match client.read() {
            Ok(Message::Binary(bytes)) => frames.push(bytes.to_vec()),
            Ok(_) => {}
            Err(error) if is_timeout(&error) => {}
            Err(_) => break,
        }
    }
    frames
}

/// The `kind` of every perf record the frames carry (`save-to-photon` /
/// `patch-round-trip`); frames that are not tagged telemetry batches holding
/// a `PerfRecord` contribute nothing.
fn perf_kinds(frames: &[Vec<u8>]) -> Vec<String> {
    frames
        .iter()
        .filter(|bytes| bytes.get(5).copied() == Some(FRAME_TAGGED_TELEMETRY))
        .filter_map(|bytes| TaggedTelemetryFrame::from_bytes(bytes))
        .flat_map(|frame| frame.events)
        .filter_map(|event| match event {
            EnrichedTelemetryEvent::PerfRecord { json } => Some(json),
            _ => None,
        })
        .map(|json| {
            json.split("\"kind\":\"")
                .nth(1)
                .and_then(|rest| rest.split('"').next())
                .unwrap_or_default()
                .to_owned()
        })
        .collect()
}

/// The counter source with a type error (`count` is declared `Int`).
fn broken_source() -> String {
    ORIGINAL_SOURCE.replace("$count: Int = 0", "$count: Int = \"oops\"")
}

/// The counter source with a real content change (new text → a `Delta`).
fn changed_source() -> String {
    ORIGINAL_SOURCE.replace("tapped {count} times", "tapped {count} times!")
}

/// The `DevTools` bridge reports a compile (`PerfRecord`) if and only if that
/// compile succeeded: a broken save ships the host an `Error` frame and the
/// bridge nothing; a good save ships the host a `Delta` and the bridge the
/// fresh perf records.
#[tokio::test]
async fn devtools_bridge_reports_perf_records_only_for_successful_compiles() {
    let root = scratch_root();
    let server = start(&root).await;
    let ws_addr = server.ws_addr();

    // A host completes the handshake; it is the oracle for "the compile ran".
    let host = tokio::task::spawn_blocking(move || connect_host(ws_addr))
        .await
        .expect("host task");
    // The DevTools client drains the snapshot-on-connect replay (the initial
    // compile's perf records) so only frames caused by the saves below remain.
    // (The connect itself is blocking too: it must run off the single runtime
    // thread, or the server's accept loop could never answer the handshake.)
    let devtools = tokio::task::spawn_blocking(connect_devtools)
        .await
        .expect("devtools task");
    let (devtools, replay) = on_blocking(devtools, |client| collect(client, REPLAY_WINDOW)).await;
    assert!(
        perf_kinds(&replay)
            .iter()
            .any(|kind| kind == "save-to-photon"),
        "the initial compile's perf records are replayed on connect, got {:?}",
        perf_kinds(&replay)
    );

    // Broken save: the host is told the compile failed …
    fs::write(root.join("main.flux"), broken_source()).expect("break main.flux");
    let (host, error) = on_blocking(host, |client| {
        next_frame(client).expect("the host hears about the save")
    })
    .await;
    assert_eq!(
        error.get(5).copied(),
        Some(FRAME_ERROR),
        "a save that fails to compile ships the host an Error frame"
    );
    // … and the bridge must not claim a reload.
    let (devtools, frames) = on_blocking(devtools, |client| collect(client, REPORT_WINDOW)).await;
    assert!(
        perf_kinds(&frames).is_empty(),
        "a failed compile must not re-broadcast the previous compile's perf records, got {:?}",
        perf_kinds(&frames)
    );

    // Good save: the host gets the patch …
    fs::write(root.join("main.flux"), changed_source()).expect("change main.flux");
    let (_host, delta) = on_blocking(host, |client| {
        next_frame(client).expect("the host hears about the save")
    })
    .await;
    assert_eq!(
        delta.get(5).copied(),
        Some(FRAME_DELTA),
        "a good save ships the host a Delta frame"
    );
    // … and the bridge reports the fresh compile.
    let (_devtools, frames) = on_blocking(devtools, |client| collect(client, REPORT_WINDOW)).await;
    let kinds = perf_kinds(&frames);
    assert!(
        kinds.iter().any(|kind| kind == "save-to-photon"),
        "a successful compile reports its perf records on the DevTools bridge, got {kinds:?}"
    );

    drop(server);
    let _ = fs::remove_dir_all(&root);
}
