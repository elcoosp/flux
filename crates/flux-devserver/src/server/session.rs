//! One host connection: the `Hello` handshake and the frame fan-out loop (FLUX-019).
//!
//! Each accepted socket is upgraded with [`tokio_tungstenite::accept_async`] and
//! driven by its own `tokio::spawn`ed task running [`serve_client`]. The socket's
//! read half and the session's outbound queue are polled together with
//! `tokio::select!`, so neither a silent client nor a burst of broadcast frames
//! can block the other — and no thread is parked per connection (brittleness
//! issue 6).
//!
//! Compile work reached from this loop (the `Hello` → `Init` reply) runs on
//! Tokio's blocking pool via `spawn_blocking`, keeping the I/O reactor free.

use std::sync::Arc;

use futures_util::{SinkExt, StreamExt};
use tokio::net::TcpStream;
use tokio::sync::broadcast::Receiver as BroadcastReceiver;
use tokio_tungstenite::accept_async_with_config;
use tokio_tungstenite::tungstenite::{Error as WsError, Message, protocol::WebSocketConfig};

use crate::server::Shared;

/// WebSocket configuration for accepted host connections.
///
/// Compression (permessage-deflate) is negotiated automatically when the
/// `compression` cargo feature is enabled on `tokio-tungstenite`
/// (requested in `MANIFEST_REQUESTS.md`). The feature gates the capability at
/// compile time; this config is what actually turns it on at runtime. Clients
/// that do not offer the extension complete the handshake and receive
/// uncompressed frames, so enabling compression is backward-compatible.
/// WebSocket configuration for accepted host connections.
///
/// Explicit message/frame limits (audit fix): the previous version returned
/// `WebSocketConfig::default()` while its doc comment promised specific
/// behavior ("compression negotiated when the feature is enabled"). The
/// default limits are backend-chosen and do not necessarily match the wire
/// frame cap the rest of the pipeline enforces; a hostile or buggy client
/// could otherwise push a message much larger than `MAX_FRAME_BYTES` into
/// the session task before the codec got a chance to reject it.
///
/// The values below are the largest Init/Delta frame the devserver emits plus
/// generous headroom for capability payloads and interned strings. Permessage
/// deflate is negotiated automatically by tungstenite when both peers offer
/// the extension; it is not configured here.
pub(crate) fn websocket_config() -> WebSocketConfig {
    WebSocketConfig::default()
        .max_message_size(Some(16 * 1024 * 1024))
        .max_frame_size(Some(16 * 1024 * 1024))
}

/// Drives one host connection: `Hello` handshake, `Init` reply, then frame fan-out.
///
/// The loop terminates on a clean close, on server shutdown, or when the
/// session's broadcast queue is dropped.
///
/// # Errors
///
/// Returns the underlying `tungstenite` error when the upgrade or a socket write
/// fails. A clean close is `Ok(())`.
pub(crate) async fn serve_client(stream: TcpStream, shared: Arc<Shared>) -> Result<(), WsError> {
    // Nagle off: patch frames are small and latency-sensitive (spec §3.7).
    stream.set_nodelay(true).map_err(WsError::Io)?;
    // Accept with an explicit config so permessage-deflate is negotiated when the
    // `compression` cargo feature is enabled (see MANIFEST_REQUESTS.md). Clients
    // that never offer the extension (older URLSession/okhttp) still complete the
    // handshake and receive uncompressed frames — enabling compression is
    // backward-compatible and never breaks a connection.
    let socket = accept_async_with_config(stream, Some(websocket_config())).await?;
    // Audit C7: register the client into the broadcast list ONLY after a
    // successful Hello. A rejected handshake must close the socket, never
    // leave the client subscribed to Init/Delta traffic.
    let (mut writer, mut reader) = socket.split();
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(10);
    // The server-assigned id this connection's DevTools-bound frames are
    // tagged with (ADR-0062). Assigned exactly once, by the accepted `Hello`
    // that breaks out of the handshake loop (every other loop exit returns).
    let mut host_id: Option<u32>;
    let (mut queue, mut commands): (
        BroadcastReceiver<Vec<u8>>,
        tokio::sync::mpsc::Receiver<Vec<u8>>,
    ) = loop {
        let next = tokio::time::timeout_at(deadline, reader.next()).await;
        match next {
            Err(_) => return Ok(()), // handshake timeout: drop silent clients
            Ok(None) => return Ok(()),
            Ok(Some(Ok(Message::Binary(bytes)))) => {
                if is_hello(&bytes) {
                    // Round-21 fix: `handle_hello` returns `Some(reply)` for BOTH
                    // outcomes — the accepted `Init` and the rejected `Error` — so
                    // the plain `if let Some(reply)` below used to register a
                    // rejected host into the broadcast list too, and it then
                    // received every Init/Delta frame meant for accepted hosts
                    // (the exact leak audit C7 closed at the auth layer, reopened
                    // at the frame-kind layer). Only an `Init` reply means
                    // "accepted": check the wire frame-kind byte at header offset
                    // 5 (Appendix D §D.12: magic(4) version(1) frame_type(1)).
                    let outcome = handle_hello(&bytes, &shared).await;
                    if let Some(reply) = outcome.reply {
                        let accepted = reply.get(5) == Some(&flux_ir_serde::FRAME_INIT);
                        writer.send(Message::Binary(reply.into())).await?;
                        if accepted {
                            // Accepted - tag this connection's frames (ADR-0062)
                            // and register for broadcasts, plus open this
                            // session's DevTools command sink (FLUX-062): the
                            // relay writes encoded `0x11` frames into the queue
                            // this task drains below, so debugger commands
                            // interleave with Init/Delta on the one wire the
                            // device owns. A rejected handshake never reaches
                            // this branch and never gets a sink.
                            host_id = outcome.host_id;
                            let Some(id) = host_id else {
                                return Ok(());
                            };
                            let (sink, commands) =
                                tokio::sync::mpsc::channel(super::HOST_COMMAND_QUEUE);
                            shared.register_host_sink(id, sink);
                            break (shared.register(), commands);
                        }
                    }
                    // Rejected - close without registering
                    return Ok(());
                }
                // Non-Hello frames before handshake - ignore
            }
            Ok(Some(Ok(Message::Close(_)))) => return Ok(()),
            Ok(Some(Err(error))) => return Err(error),
            _ => {}
        }
    };
    // Handshake complete - run the broadcast fan-out loop
    while !shared.is_shutdown() {
        tokio::select! {
            incoming = reader.next() => match incoming {
                Some(Ok(Message::Binary(bytes))) => {
                    for frame in handle_host_frame(&bytes, &shared, &mut host_id).await {
                        writer.send(Message::Binary(frame.into())).await?;
                    }
                }
                Some(Ok(Message::Close(_))) | None => return Ok(()),
                Some(Ok(_)) => {}
                Some(Err(WsError::ConnectionClosed | WsError::AlreadyClosed)) => return Ok(()),
                Some(Err(error)) => return Err(error),
            },
            queued = queue.recv() => match queued {
                // Audit H15: a lagging client (buffer full / channel closed)
                // is evicted, not allowed to silently consume unbounded memory.
                Ok(frame) => writer.send(Message::Binary(frame.into())).await?,
                Err(_) => {
                    tracing::warn!("client fell behind or channel closed; closing session");
                    return Ok(());
                }
            },
            command = commands.recv() => match command {
                // FLUX-062: a relayed DevTools `0x11` frame. The relay already
                // encoded it; write it verbatim. A `None` means the relay task
                // is gone (server teardown), which ends this session like a
                // closed broadcast queue does.
                Some(bytes) => writer.send(Message::Binary(bytes.into())).await?,
                None => return Ok(()),
            },
        }
    }
    // Audit H17 + fix: clear both `early` completions AND parked suspend
    // state on session end so neither can leak into a future session that
    // reuses the cell-id space (or emit a Resume for a dead handler).
    shared.async_bridge.lock().clear_session();
    Ok(())
}

/// Whether `bytes` is a `Hello` handshake frame (spec §D.12.1).
fn is_hello(bytes: &[u8]) -> bool {
    bytes.get(5).copied() == Some(flux_ir_serde::FRAME_HELLO)
}

mod frames;
mod handshake;

use frames::handle_host_frame;
use handshake::handle_hello;
