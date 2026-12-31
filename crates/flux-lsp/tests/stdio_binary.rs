//! FLUX-024 end-to-end test: the REAL `flux-lsp` binary, spawned the way an
//! editor's client spawns it and spoken to over its process pipes with
//! `Content-Length`-framed JSON-RPC.
//!
//! This is the only transport the VS Code extension (FLUX-026) ever uses, so
//! it is the only place the process-level lifecycle contract can be pinned:
//! the server must answer `initialize` with its real capabilities, push
//! `textDocument/publishDiagnostics` for an opened broken document, and — the
//! teardown every editor performs — terminate with exit code 0 after
//! `shutdown` → `exit`, and with a non-zero code when `exit` arrives without
//! a `shutdown` (LSP 3.17 §Lifecycle). A server that ignores `exit` outlives
//! every window reload as an orphaned process, which is exactly what the
//! in-memory loopback test could never observe.

use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

/// Ceiling for one request/response round-trip or for the process to exit.
const ROUND_TRIP: Duration = Duration::from_secs(30);

/// LSP 3.17 §`ErrorCode`: a request arrived before `initialize` completed.
const SERVER_NOT_INITIALIZED: i64 = -32002;

/// A fixture whose parse error sits on line 3, column 1 (0-based 2:0).
const BROKEN: &str = "compo Broken\n  if true {\n";
const BROKEN_URI: &str = "file:///broken.flux";

/// The editor side of an LSP session: the spawned server plus its pipes.
///
/// Dropping it kills the process, so a server that fails to exit never
/// outlives the test that spawned it.
struct Editor {
    child: Child,
    stdin: ChildStdin,
    inbox: Receiver<Value>,
}

impl Editor {
    /// Spawns the real binary and starts the thread that drains its stdout.
    fn spawn() -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_flux-lsp"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn flux-lsp");
        let stdin = child.stdin.take().expect("stdin pipe");
        let stdout = child.stdout.take().expect("stdout pipe");
        let (tx, inbox) = mpsc::channel();
        thread::spawn(move || pump_messages(stdout, &tx));
        Self {
            child,
            stdin,
            inbox,
        }
    }

    /// Frames `message` and writes it to the server's stdin.
    fn send(&mut self, message: &Value) {
        let body = serde_json::to_vec(message).expect("serialize message");
        write!(self.stdin, "Content-Length: {}\r\n\r\n", body.len()).expect("write header");
        self.stdin.write_all(&body).expect("write body");
        self.stdin.flush().expect("flush stdin");
    }

    /// Waits for the next JSON-RPC message the server writes to stdout.
    fn receive(&self) -> Value {
        self.inbox
            .recv_timeout(ROUND_TRIP)
            .expect("a server message within the round-trip ceiling")
    }

    /// Waits for the server process to terminate and returns its status.
    fn wait_for_exit(&mut self) -> ExitStatus {
        let deadline = Instant::now() + ROUND_TRIP;
        loop {
            if let Some(status) = self.child.try_wait().expect("poll flux-lsp") {
                return status;
            }
            assert!(
                Instant::now() < deadline,
                "flux-lsp did not exit within {ROUND_TRIP:?}"
            );
            thread::sleep(Duration::from_millis(20));
        }
    }
}

impl Drop for Editor {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Reads framed JSON-RPC messages off the server's stdout until EOF or a
/// malformed frame, forwarding each parsed message to `tx`.
fn pump_messages(stdout: ChildStdout, tx: &Sender<Value>) {
    let mut reader = BufReader::new(stdout);
    while let Some(length) = read_content_length(&mut reader) {
        let mut body = vec![0; length];
        if reader.read_exact(&mut body).is_err() {
            return;
        }
        if let Ok(message) = serde_json::from_slice(&body) {
            if tx.send(message).is_err() {
                return;
            }
        }
    }
}

/// Consumes one frame's headers and returns its `Content-Length`, or `None`
/// at EOF or when the frame carries no parsable length.
fn read_content_length(reader: &mut BufReader<ChildStdout>) -> Option<usize> {
    let mut length = None;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 {
            return None;
        }
        if line.trim_end().is_empty() {
            return length;
        }
        if let Some(value) = line.strip_prefix("Content-Length: ") {
            length = value.trim().parse().ok();
        }
    }
}

fn request(id: u64, method: &str, params: &Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})
}

fn notification(method: &str, params: &Value) -> Value {
    json!({"jsonrpc": "2.0", "method": method, "params": params})
}

/// Runs `initialize` → `initialized` with the client `capabilities` and
/// returns the `InitializeResult`.
fn handshake_with(editor: &mut Editor, capabilities: &Value) -> Value {
    editor.send(&request(
        1,
        "initialize",
        &json!({"capabilities": capabilities}),
    ));
    let result = editor.receive()["result"].clone();
    editor.send(&notification("initialized", &json!({})));
    result
}

/// Runs `initialize` → `initialized` on a client that negotiates nothing.
fn handshake(editor: &mut Editor) -> Value {
    handshake_with(editor, &json!({}))
}

/// A client offering both position encodings (LSP 3.17 §Position Encoding).
fn both_encodings() -> Value {
    json!({"general": {"positionEncodings": ["utf-8", "utf-16"]}})
}

fn did_open(text: &str) -> Value {
    let document = json!({
        "uri": BROKEN_URI,
        "languageId": "flux",
        "version": 1,
        "text": text,
    });
    notification("textDocument/didOpen", &json!({"textDocument": document}))
}

#[test]
fn editor_session_publishes_diagnostics_and_exits_cleanly() {
    let mut editor = Editor::spawn();
    let capabilities = handshake(&mut editor)["capabilities"].clone();
    assert_eq!(
        capabilities["textDocumentSync"], 2,
        "sync kind must be INCREMENTAL"
    );
    // A client that offered no encoding gets the spec default. VS Code's
    // client offers none and REJECTS any other answer ("Unsupported position
    // encoding"), which left the extension's diagnostics dead (FLUX-026).
    assert_eq!(capabilities["positionEncoding"], "utf-16");

    editor.send(&did_open(BROKEN));
    let published = editor.receive();
    assert_eq!(published["method"], "textDocument/publishDiagnostics");
    let diagnostics = &published["params"]["diagnostics"];
    assert_eq!(published["params"]["uri"], BROKEN_URI);
    assert_eq!(
        diagnostics[0]["range"]["start"],
        json!({"line": 2, "character": 0})
    );
    assert_eq!(diagnostics[0]["source"], "parse");

    editor.send(&request(2, "shutdown", &Value::Null));
    assert_eq!(editor.receive()["result"], Value::Null);
    editor.send(&notification("exit", &Value::Null));
    let status = editor.wait_for_exit();
    assert!(
        status.success(),
        "shutdown → exit must terminate the server with code 0, got {status}"
    );
}

/// UTF-8 byte columns are used only with a client that offered them.
#[test]
fn initialize_negotiates_utf8_only_when_the_client_offers_it() {
    let mut editor = Editor::spawn();
    let capabilities = handshake_with(&mut editor, &both_encodings())["capabilities"].clone();
    assert_eq!(capabilities["positionEncoding"], "utf-8");
    editor.send(&request(2, "shutdown", &Value::Null));
    assert_eq!(editor.receive()["result"], Value::Null);
    editor.send(&notification("exit", &Value::Null));
    let status = editor.wait_for_exit();
    assert!(
        status.success(),
        "shutdown → exit must exit cleanly, got {status}"
    );
}

#[test]
fn exit_without_shutdown_terminates_with_a_non_zero_code() {
    let mut editor = Editor::spawn();
    handshake(&mut editor);
    editor.send(&notification("exit", &Value::Null));
    let status = editor.wait_for_exit();
    assert!(
        !status.success(),
        "LSP 3.17 §Lifecycle: `exit` before `shutdown` exits 1, got {status}"
    );
}

#[test]
fn requests_before_initialize_are_rejected_as_not_initialized() {
    let mut editor = Editor::spawn();
    editor.send(&request(1, "shutdown", &Value::Null));
    let reply = editor.receive();
    assert_eq!(reply["error"]["code"], SERVER_NOT_INITIALIZED);
}
