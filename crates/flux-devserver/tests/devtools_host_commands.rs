//! FLUX-062 DevTools → host command loop — server-side forwarding e2e.
//!
//! Pins the row's acceptance criterion through the real seams: the "ship it,
//! not scaffold it" bar (roadmap §6) requires the debugger to drive a *real
//! running host*, and ADR-0039's decision wires that control path as
//! `DebugCommand` (`0x11`) frames relayed from the `:7333` DevTools endpoint
//! to the host's `:7331` session socket. The relay was a drain-and-discard
//! stub (`server.rs` "observed but not forwarded"); these tests pin the real
//! behavior: a DevTools client's command reaches every accepted host session
//! over its socket with the echo `command_id` intact, and a session that
//! went away is pruned instead of blocking the relay.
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
use flux_ir_serde::{DebugCommand, DebugCommandFrame, FRAME_DEBUG_COMMAND, FRAME_INIT, Frame};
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
    let dir = std::env::temp_dir().join(format!("flux-hostcmd-{nanos}"));
    fs::create_dir_all(&dir).expect("scratch dir");
    for entry in fs::read_dir(&src).expect("read example dir") {
        let entry = entry.expect("example entry");
        if entry.path().is_file() {
            fs::copy(entry.path(), dir.join(entry.file_name())).expect("copy example file");
        }
    }
    dir
}

/// Fixed DevTools ports for this file's tests (the `debug_bridge/tests.rs`
/// convention: unique among the test suites' fixed endpoints to avoid a
/// parallel-run bind race). One per test — the `#[tokio::test]` fns in a
/// suite run concurrently, so a single shared port would let a second
/// server bind fail or a client attach to the wrong instance.
const DEVTOOLS_TEST_PORT_BASE: u16 = 17405;

fn connect_client(addr: SocketAddr) -> Client {
    let url = format!("ws://{addr}/");
    let (socket, _response) = connect(url).expect("ws connect");
    socket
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

/// Sends a DevTools command from a real `:7333` client socket.
fn send_command(client: &mut Client, command_id: u32, command: DebugCommand) {
    let bytes = DebugCommandFrame::new(command_id, command).to_bytes();
    assert_eq!(bytes.get(5).copied(), Some(FRAME_DEBUG_COMMAND));
    client
        .send(Message::Binary(bytes.into()))
        .expect("send command");
}

/// A blocking workhorse run on the blocking pool: drives `f` with the running
/// server handle's addresses (the current-thread runtime must stay free to
/// serve the server tasks).
async fn with_clients<T>(
    root: &Path,
    devtools_port: u16,
    f: impl FnOnce(SocketAddr, SocketAddr) -> T + Send + 'static,
) -> T
where
    T: Send + 'static,
{
    let config = ServerConfig::new(root)
        .with_ws_addr("127.0.0.1:0".parse::<SocketAddr>().expect("addr"))
        .with_http_addr("127.0.0.1:0".parse::<SocketAddr>().expect("addr"))
        .with_devtools_port(devtools_port);
    let server = DevServer::start(config).await.expect("server starts");
    let (ws, devtools) = (server.ws_addr(), server.devtools_addr());
    let result = tokio::task::spawn_blocking(move || f(ws, devtools))
        .await
        .expect("blocking task");
    server.shutdown();
    result
}

fn devtools_connect(addr: SocketAddr) -> Client {
    let url = format!("ws://{addr}/devtools");
    let (socket, _response) = connect(url).expect("devtools ws connect");
    socket
}

/// A DevTools `Pause` (id `7`) reaches the live host session over its `:7331`
/// socket with the echo `command_id` intact, and the session stays healthy
/// (a follow-up command arrives too).
#[tokio::test]
async fn command_reaches_the_live_host_session_intact() {
    let root = scratch_root();
    with_clients(&root, DEVTOOLS_TEST_PORT_BASE, move |ws, devtools| {
        let mut host = connect_client(ws);
        handshake(&mut host, "ios", "iPhone17,1");
        let mut ui = devtools_connect(devtools);

        send_command(&mut ui, 7, DebugCommand::Pause);
        let got = next_frame(&mut host).expect("host must receive the command");
        assert_eq!(got.get(5).copied(), Some(FRAME_DEBUG_COMMAND));
        let decoded = DebugCommandFrame::from_bytes(&got)
            .expect("the relayed frame must decode as a DebugCommand");
        assert_eq!(decoded.command_id, 7, "the echo id must survive the relay");
        assert_eq!(decoded.command, DebugCommand::Pause);

        // Breakpoint + resume commands relay with the same fidelity.
        send_command(
            &mut ui,
            8,
            DebugCommand::SetBreakpoint {
                bytecode_offset: 24,
            },
        );
        let got = next_frame(&mut host).expect("host must receive the breakpoint");
        let decoded = DebugCommandFrame::from_bytes(&got).expect("breakpoint decodes");
        assert_eq!(
            decoded.command,
            DebugCommand::SetBreakpoint {
                bytecode_offset: 24
            },
        );
        assert_eq!(decoded.command_id, 8);

        send_command(&mut ui, 9, DebugCommand::Resume);
        let decoded =
            DebugCommandFrame::from_bytes(&next_frame(&mut host).expect("resume arrives"))
                .expect("resume decodes");
        assert_eq!(
            (decoded.command_id, decoded.command),
            (9, DebugCommand::Resume)
        );
    })
    .await;
}

/// Every connected host session receives the command (the v1 wire frame has
/// no target field, so the relay is a documented fan-out to all live hosts).
#[tokio::test]
async fn command_fans_out_to_every_connected_host() {
    let root = scratch_root();
    with_clients(&root, DEVTOOLS_TEST_PORT_BASE + 1, move |ws, devtools| {
        let mut ios = connect_client(ws);
        handshake(&mut ios, "ios", "iPhone17,1");
        let mut android = connect_client(ws);
        handshake(&mut android, "android", "Pixel 9");
        let mut ui = devtools_connect(devtools);

        send_command(&mut ui, 42, DebugCommand::Step);
        for (host, name) in [(&mut ios, "ios"), (&mut android, "android")] {
            let decoded = DebugCommandFrame::from_bytes(
                &next_frame(host)
                    .unwrap_or_else(|| panic!("{name} session must receive the relayed command")),
            )
            .expect("relayed frame decodes");
            assert_eq!(decoded.command_id, 42);
            assert_eq!(decoded.command, DebugCommand::Step);
        }
    })
    .await;
}

/// A session that went away is pruned by the relay instead of being written
/// into forever: the command still reaches hosts that are (or become) live.
#[tokio::test]
async fn departed_session_is_pruned_and_a_new_host_receives_commands() {
    let root = scratch_root();
    with_clients(&root, DEVTOOLS_TEST_PORT_BASE + 2, move |ws, devtools| {
        let mut gone = connect_client(ws);
        handshake(&mut gone, "ios", "iPhone17,1");
        drop(gone);
        // Give the server's session task a beat to observe the close.
        std::thread::sleep(Duration::from_millis(150));

        let mut fresh = connect_client(ws);
        handshake(&mut fresh, "android", "Pixel 9");
        let mut ui = devtools_connect(devtools);

        send_command(
            &mut ui,
            11,
            DebugCommand::ClearBreakpoint { bytecode_offset: 4 },
        );
        let decoded = DebugCommandFrame::from_bytes(
            &next_frame(&mut fresh).expect("the live session receives the command"),
        )
        .expect("relayed frame decodes");
        assert_eq!(
            decoded.command,
            DebugCommand::ClearBreakpoint { bytecode_offset: 4 }
        );
        assert_eq!(decoded.command_id, 11);
    })
    .await;
}
