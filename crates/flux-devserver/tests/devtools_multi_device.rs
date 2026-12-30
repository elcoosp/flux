//! FLUX-061 DevTools multi-device connect — server-side attribution e2e.
//!
//! Pins the row's acceptance criterion through the real seams: two mock host
//! applications connect to a real [`DevServer`] over WebSocket (the same
//! `:7331` channel a device uses), stream `Telemetry` frames, and a real
//! DevTools client connects to `:7333`. Every DevTools-bound frame must carry
//! the server-assigned stable `host_id` of the connection that produced it
//! (`0x13` TaggedTelemetry / `0x14` TaggedHostAnnounce, ADR-0062), so the two
//! streams can be rendered independently — per-connection attribution, not
//! "whichever host announced most recently" (the FLUX-061 protocol-gap note's
//! own prescription).
//!
//! Every blocking WS interaction runs inside `spawn_blocking` so the
//! current-thread test runtime keeps serving the server tasks (the
//! `auth_token.rs` convention).

use std::fs;
use std::io::ErrorKind;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use flux_devserver::{DevServer, ServerConfig};
use flux_ir_serde::{
    EnrichedTelemetryEvent, FRAME_INIT, Frame, TaggedHostAnnounceFrame, TaggedTelemetryFrame,
    TelemetryEvent, TelemetryFrame,
};
use flux_syntax::Value;
use tokio_tungstenite::tungstenite::stream::MaybeTlsStream;
use tokio_tungstenite::tungstenite::{Message, WebSocket, connect};

type Client = WebSocket<MaybeTlsStream<std::net::TcpStream>>;

fn scratch_root() -> PathBuf {
    let src = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/counter")
        .canonicalize()
        .expect("examples/counter must exist");
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!("flux-multidevice-{nanos}"));
    fs::create_dir_all(&dir).expect("scratch dir");
    for entry in fs::read_dir(&src).expect("read example dir") {
        let entry = entry.expect("example entry");
        if entry.path().is_file() {
            fs::copy(entry.path(), dir.join(entry.file_name())).expect("copy example file");
        }
    }
    dir
}

/// Fixed DevTools port for this test (the `debug_bridge/tests.rs`
/// convention: `serve_devtools` binds the configured addr itself, so a `0`
/// port would never be discoverable; this port is unique among the test
/// suites' fixed endpoints to avoid a parallel-run bind race).
const DEVTOOLS_TEST_PORT: u16 = 17401;

async fn start(root: &Path) -> flux_devserver::RunningServer {
    let config = ServerConfig::new(root)
        .with_ws_addr("127.0.0.1:0".parse::<SocketAddr>().expect("addr"))
        .with_http_addr("127.0.0.1:0".parse::<SocketAddr>().expect("addr"))
        .with_devtools_port(DEVTOOLS_TEST_PORT);
    DevServer::start(config).await.expect("server starts")
}

fn connect_client(addr: SocketAddr) -> Client {
    let url = format!("ws://{addr}/");
    let (socket, _response) = connect(url).expect("ws connect");
    socket
}

fn connect_devtools(addr: SocketAddr) -> Client {
    let url = format!("ws://{addr}/devtools");
    let (socket, _response) = connect(url).expect("devtools ws connect");
    socket
}

/// The DevTools endpoint the fixed test port serves.
fn devtools_client() -> Client {
    connect_devtools(
        format!("127.0.0.1:{DEVTOOLS_TEST_PORT}")
            .parse::<SocketAddr>()
            .expect("devtools addr"),
    )
}

/// Completes the `Hello` handshake, asserting the host was accepted (`Init`).
fn handshake(client: &mut Client, platform: &str, device: &str) {
    let hello = Frame::hello(platform, device, &[]).to_bytes();
    client.send(Message::Binary(hello.into())).expect("hello");
    let reply = next_frame(client);
    assert_eq!(
        reply.as_deref().and_then(|b| b.get(5).copied()),
        Some(FRAME_INIT),
        "host {platform}/{device} must be accepted with an Init frame"
    );
}

/// One `Telemetry` frame carrying a single `VmStep` at `offset`.
fn telemetry_frame(offset: u32) -> Vec<u8> {
    TelemetryFrame {
        version: flux_ir_serde::PROTOCOL_VERSION,
        event_count: 1,
        events: vec![TelemetryEvent::VmStep {
            bytecode_offset: offset,
            opcode: 0x01,
            registers: Box::new([const { Value::Null }; 16]),
            gas_remaining: 1000,
        }],
    }
    .to_bytes()
}

fn set_read_timeout(client: &Client, ms: u64) {
    if let MaybeTlsStream::Plain(stream) = client.get_ref() {
        stream
            .set_read_timeout(Some(Duration::from_millis(ms)))
            .expect("read timeout");
    }
}

fn next_frame(client: &mut Client) -> Option<Vec<u8>> {
    let deadline = Instant::now() + Duration::from_secs(5);
    set_read_timeout(client, 50);
    while Instant::now() < deadline {
        match client.read() {
            Ok(Message::Binary(bytes)) => return Some(bytes.to_vec()),
            Ok(_) => continue,
            Err(tokio_tungstenite::tungstenite::Error::Io(e))
                if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
            Err(_) => return None,
        }
    }
    None
}

/// Collects binary frames from the DevTools channel until `window` elapses.
fn collect(client: &mut Client, window: Duration) -> Vec<Vec<u8>> {
    let deadline = Instant::now() + window;
    set_read_timeout(client, 20);
    let mut frames = Vec::new();
    while Instant::now() < deadline {
        match client.read() {
            Ok(Message::Binary(bytes)) => frames.push(bytes.to_vec()),
            Ok(_) => continue,
            Err(tokio_tungstenite::tungstenite::Error::Io(e))
                if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
            Err(_) => break,
        }
    }
    frames
}

/// The `(bytecode_offset, host_id)` pair of the frame's first VmStep event,
/// or `None` for non-VmStep frames (e.g. server-originated perf records,
/// which are untagged by design).
fn vm_step_of(frame: &TaggedTelemetryFrame) -> Option<(u32, u32)> {
    match &frame.events[0] {
        EnrichedTelemetryEvent::VmStep {
            bytecode_offset, ..
        } => Some((*bytecode_offset, frame.host_id)),
        _ => None,
    }
}

/// The two mock hosts' telemetry must reach the DevTools client tagged with
/// the id of the connection that emitted each frame — including a frame sent
/// AFTER both hosts have announced (the case the most-recent-announce routing
/// could never attribute correctly).
#[tokio::test]
async fn two_hosts_stream_attributed_independently() {
    let root = scratch_root();
    let server = start(&root).await;
    let ws_addr = server.ws_addr();

    // Host A announces and streams one event while it is the only host.
    let mut host_a = tokio::task::spawn_blocking(move || {
        let mut client = connect_client(ws_addr);
        handshake(&mut client, "ios", "sim-a");
        client
            .send(Message::Binary(telemetry_frame(111).into()))
            .expect("host a telemetry");
        client
    })
    .await
    .expect("host a task");
    // Host B announces and streams one event; B is now the most-recent host.
    let host_b = tokio::task::spawn_blocking(move || {
        let mut client = connect_client(ws_addr);
        handshake(&mut client, "android", "dev-b");
        client
            .send(Message::Binary(telemetry_frame(222).into()))
            .expect("host b telemetry");
        client
    })
    .await
    .expect("host b task");

    // The DevTools client connects LAST: it must receive both identities and
    // both cached events on connect (snapshot-on-connect, FLUX-039), each
    // tagged with its originating connection.
    let (mut devtools, replay) = tokio::task::spawn_blocking(move || {
        let mut client = devtools_client();
        let replay = collect(&mut client, Duration::from_secs(2));
        (client, replay)
    })
    .await
    .expect("devtools task");

    let announces: Vec<TaggedHostAnnounceFrame> = replay
        .iter()
        .filter_map(|b| TaggedHostAnnounceFrame::from_bytes(b))
        .collect();
    assert_eq!(
        announces.len(),
        2,
        "both host identities must be announced on connect; got {replay:?}"
    );
    let id_a = announces
        .iter()
        .find(|a| a.platform == "ios" && a.device == "sim-a")
        .map_or_else(|| panic!("missing host A announce"), |a| a.host_id);
    let id_b = announces
        .iter()
        .find(|a| a.platform == "android" && a.device == "dev-b")
        .map_or_else(|| panic!("missing host B announce"), |a| a.host_id);
    assert_ne!(id_a, id_b, "each connection gets its own stable host id");

    let replayed: Vec<(u32, u32)> = replay
        .iter()
        .filter_map(|b| TaggedTelemetryFrame::from_bytes(b))
        .filter_map(|f| vm_step_of(&f))
        .collect();
    assert!(
        replayed.contains(&(111, id_a)),
        "host A's pre-connect event must replay tagged with A's id; got {replayed:?}"
    );
    assert!(
        replayed.contains(&(222, id_b)),
        "host B's pre-connect event must replay tagged with B's id; got {replayed:?}"
    );

    // The attribution killer: host A streams AGAIN after B announced. The
    // event must still carry A's id, not the most-recent announcer's.
    tokio::task::spawn_blocking(move || {
        host_a
            .send(Message::Binary(telemetry_frame(333).into()))
            .expect("host a second telemetry");
    })
    .await
    .expect("host a live task");
    let live = tokio::task::spawn_blocking(move || collect(&mut devtools, Duration::from_secs(2)))
        .await
        .expect("devtools live task");

    server.shutdown();
    drop(host_b);
    let _ = fs::remove_dir_all(&root);
    assert!(
        live.iter()
            .filter_map(|b| TaggedTelemetryFrame::from_bytes(b))
            .filter_map(|f| vm_step_of(&f))
            .any(|pair| pair == (333, id_a)),
        "post-both-announces event must be attributed to host A; got {live:?}"
    );
}
