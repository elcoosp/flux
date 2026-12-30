//! The WebSocket patch channel, HTTP asset server, and file watcher (FLUX-019).
//!
//! [`DevServer::start`] binds all three and returns a [`RunningServer`] handle
//! carrying the bound addresses and a shutdown switch.
//!
//! The WebSocket side is fully asynchronous: [`tokio_tungstenite::accept_async`]
//! upgrades each accepted socket and one `tokio::spawn`ed task drives it, so a
//! slow or silent client can never stall the accept loop or another session.
//! Compile work — the only CPU-bound step — is pushed onto Tokio's blocking pool
//! with `spawn_blocking`, keeping the I/O reactor free (brittleness issue 6).

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use parking_lot::Mutex;
use tokio::net::TcpListener;
use tokio::sync::broadcast::{self, Receiver as BroadcastReceiver, Sender as BroadcastSender};

use crate::config::ServerConfig;
use crate::debug_bridge::DevToolsRouter;
use crate::error::DevServerError;
use crate::pipeline::Pipeline;
use crate::watch::{Watcher, collect_flux_sources};
use flux_ir_serde::DebugCommandFrame;

mod session;

/// Upper bound on per-session queued `DebugCommand` frames. A host session
/// always drains its queue in the same `select!` that services the socket, so
/// this only fills when the host's TCP write stalls; beyond it the session is
/// evicted like a lagging broadcast client (audit H15's policy, command side).
const HOST_COMMAND_QUEUE: usize = 64;

/// Shared server state: the compile pipeline plus the connected clients' queues.
#[derive(Debug)]
pub(crate) struct Shared {
    pub(crate) pipeline: Mutex<Pipeline>,
    /// Pairs host `AwaitSuspend` reports with capability completions and emits
    /// `Resume` frames (roadmap Phase 2).
    pub(crate) async_bridge: Mutex<crate::AsyncBridge>,
    /// Routes host telemetry (over the patch channel) to subscribed DevTools
    /// clients. Shared between the host accept loop and `serve_devtools` so a
    /// single router fans events out to every connected DevTools app.
    pub(crate) devtools_router: std::sync::Arc<parking_lot::Mutex<DevToolsRouter>>,
    clients: Mutex<BroadcastSender<Vec<u8>>>,
    shutdown: AtomicBool,
    /// Monotonic per-connection id source: every accepted host handshake
    /// takes the next id, which tags all of that connection's DevTools-bound
    /// frames (ADR-0062 / FLUX-061). Ids start at 1; `0` means "no identity".
    next_host_id: AtomicU32,
    /// Optional pairing token every host handshake must present (Appendix D
    /// §D.12.1, `flux dev --token`). `None` = accept any host (default open
    /// localhost loop).
    auth_token: Option<String>,
    /// Live host sessions' command sinks, keyed by the server-assigned
    /// connection id (ADR-0062): each accepted session registers an mpsc
    /// sender whose receiver its own task drains into the socket, so
    /// DevTools-bound `0x11` frames interleave with Init/Delta broadcast
    /// frames on the one wire the device owns (FLUX-062).
    host_commands: Mutex<BTreeMap<u32, tokio::sync::mpsc::Sender<Vec<u8>>>>,
}

impl Shared {
    fn new(
        pipeline: Pipeline,
        devtools_router: std::sync::Arc<parking_lot::Mutex<DevToolsRouter>>,
        auth_token: Option<String>,
    ) -> Self {
        let (tx, _rx) = broadcast::channel(1024);
        Self {
            pipeline: Mutex::new(pipeline),
            async_bridge: Mutex::new(crate::AsyncBridge::new()),
            devtools_router,
            clients: Mutex::new(tx),
            shutdown: AtomicBool::new(false),
            next_host_id: AtomicU32::new(0),
            auth_token,
            host_commands: Mutex::new(BTreeMap::new()),
        }
    }

    /// Registers an accepted host session's command sink under its
    /// server-assigned id (ADR-0062). Called only after the `Hello` handshake
    /// produced an `Init` reply (audit C7: a rejected handshake never gets a
    /// sink, so it can never receive commands).
    pub(crate) fn register_host_sink(
        &self,
        host_id: u32,
        sink: tokio::sync::mpsc::Sender<Vec<u8>>,
    ) {
        self.host_commands.lock().insert(host_id, sink);
    }

    /// Writes `bytes` (an encoded `0x11` `DebugCommand` frame) into every live
    /// host session's command sink. Returns the number of sessions reached.
    /// Sinks whose session task died (receiver dropped) or whose socket stalled
    /// past [`HOST_COMMAND_QUEUE`] are pruned here — the registry self-cleans,
    /// so a departed device never wedges the relay (audit H15's eviction
    /// policy applied to the command direction).
    pub(crate) fn forward_command(&self, bytes: Vec<u8>) -> usize {
        use tokio::sync::mpsc::error::TrySendError;
        let mut reached = 0;
        self.host_commands
            .lock()
            .retain(|id, sink| match sink.try_send(bytes.clone()) {
                Ok(()) => {
                    reached += 1;
                    true
                }
                Err(TrySendError::Full(_)) => {
                    tracing::warn!(host = id, "host command queue stalled; session evicted");
                    false
                }
                Err(TrySendError::Closed(_)) => false,
            });
        reached
    }

    /// The next stable per-connection host id (ADR-0062): starts at `1`, so
    /// `0` stays reserved as the "no identity" tag for un-attributed events.
    pub(crate) fn next_host_id(&self) -> u32 {
        self.next_host_id
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            + 1
    }

    /// Subscribes a new host to broadcast frames. Only called after a
    /// successful handshake (audit C7).
    fn register(&self) -> BroadcastReceiver<Vec<u8>> {
        self.clients.lock().subscribe()
    }

    /// Fans `frame` out to every connected client. A lagging client (buffer
    /// full) is silently dropped — its session task will observe the
    /// `RecvError::Lagged` and close the connection (audit H15).
    pub(crate) fn broadcast(&self, frame: Vec<u8>) {
        // Audit H15: bounded broadcast channel; lagging clients (buffer full on
        // 1024 items) are evicted by their session task which observes
        // RecvError::Lagged and closes the socket. A send fails only when no
        // subscribers remain, which is a normal idle state, not an error.
        if self.clients.lock().send(frame).is_err() {
            tracing::trace!("broadcast: no active subscribers");
        }
    }

    pub(crate) fn is_shutdown(&self) -> bool {
        self.shutdown.load(Ordering::Relaxed)
    }
}

/// Entry point for launching the dev server.
#[derive(Debug)]
pub struct DevServer;

impl DevServer {
    /// Binds the WebSocket patch channel, the HTTP asset server and the file
    /// watcher, performs the initial compile, and returns the running handle.
    ///
    /// # Errors
    ///
    /// Returns [`DevServerError::Bind`] when either listener cannot bind, and
    /// [`DevServerError::Watch`] when the project root cannot be watched.
    ///
    /// # Examples
    ///
    /// ```rust,no_run
    /// # async fn run() -> Result<(), flux_devserver::DevServerError> {
    /// use flux_devserver::{DevServer, ServerConfig};
    ///
    /// let server = DevServer::start(ServerConfig::new(".")).await?;
    /// println!("patch channel on {}", server.ws_addr());
    /// server.shutdown();
    /// # Ok(())
    /// # }
    /// ```
    pub async fn start(config: ServerConfig) -> Result<RunningServer, DevServerError> {
        let (ws_listener, ws_addr) = bind_ws(config.ws_addr()).await?;
        let (http_listener, http_addr) = bind_http(config.http_addr()).await?;

        let mut pipeline = Pipeline::new(config.root(), config.profile());
        for (path, source) in collect_flux_sources(config.root()) {
            pipeline.set_source(&path, source);
        }
        // Build the shared DevTools router up front (from the freshly assembled
        // pipeline's source map) so both the host patch-channel accept loop and
        // the `:7333` DevTools endpoint fan telemetry out through one router.
        // This lets the iOS host send telemetry over the existing `:7331`
        // WebSocket (the only port the Simulator forwards) instead of opening a
        // separate device→:7333 socket that the Simulator cannot reach.
        let (host_command_tx, mut host_command_rx) =
            tokio::sync::mpsc::channel::<DebugCommandFrame>(1024);
        let source_map = pipeline.devtools_source_map();
        let devtools_router = std::sync::Arc::new(parking_lot::Mutex::new(DevToolsRouter::new(
            source_map,
            host_command_tx.clone(),
        )));
        let shared = Arc::new(Shared::new(
            pipeline,
            devtools_router,
            config.auth_token().map(str::to_owned),
        ));
        initial_compile(&shared);

        let watcher = Watcher::spawn(&config, Arc::clone(&shared))?;
        let accept_task = spawn_accept_loop(ws_listener, Arc::clone(&shared));
        let relay_shared = Arc::clone(&shared);
        let http_task = crate::assets::spawn(http_listener, config.root().to_path_buf());

        // DevTools WebSocket endpoint (spec §4.1): enriches host telemetry with
        // source spans and relays `DebugCommand`s. Binds to the config-driven
        // address (default 127.0.0.1:7333, NOT 0.0.0.0) so a `--ws-host 0.0.0.0`
        // LAN exposure does not also expose DevTools without an explicit opt-in.
        let devtools_addr = config.devtools_addr();
        // The command relay (FLUX-062): DevTools clients mint `0x11`
        // `DebugCommand` frames that the bridge routes into this task, which
        // encodes them and writes one copy into every live host session's
        // command sink. Each session's own task drains its sink into the
        // host's `:7331` socket, so a debugger's Pause/Step/Resume reaches the
        // device over the same wire its telemetry comes from (ADR-0039: "the
        // debugger can control VM execution"). The v1 wire frame has no target
        // field, so the relay is a fan-out to all connected hosts — every
        // device obeys the same console.
        let command_relay = tokio::spawn(async move {
            while let Some(frame) = host_command_rx.recv().await {
                // Encoding + `try_send` fan-out are synchronous, allocation-only
                // steps (no socket I/O here — each session task owns its own
                // write half), so they stay inline on the reactor.
                let bytes = frame.to_bytes();
                let reached = Arc::clone(&relay_shared).forward_command(bytes);
                if reached == 0 {
                    tracing::debug!("devtools command: no live host session; dropped");
                }
            }
        });
        let devtools_task = tokio::spawn({
            let router = std::sync::Arc::clone(&shared.devtools_router);
            let token = config.auth_token().map(str::to_owned);
            async move {
                if let Err(e) =
                    crate::debug_bridge::serve_devtools(devtools_addr, router, token).await
                {
                    tracing::warn!(error = %e, "devtools endpoint stopped");
                }
            }
        });

        tracing::info!(%ws_addr, %http_addr, %devtools_addr, root = %config.root().display(), "flux dev server started");
        Ok(RunningServer {
            shared,
            ws_addr,
            http_addr,
            devtools_addr,
            root: config.root().to_path_buf(),
            tasks: vec![accept_task, http_task, command_relay, devtools_task],
            watcher,
        })
    }
}

/// Binds the asynchronous WebSocket listener, returning it and its resolved
/// address (a configured port of `0` resolves to the chosen port).
async fn bind_ws(addr: SocketAddr) -> Result<(TcpListener, SocketAddr), DevServerError> {
    let bind_error = |source| DevServerError::Bind {
        kind: "websocket",
        addr,
        source,
    };
    let listener = TcpListener::bind(addr).await.map_err(bind_error)?;
    let resolved = listener.local_addr().map_err(bind_error)?;
    Ok((listener, resolved))
}

/// Binds the HTTP asset listener, returning it and its resolved address.
async fn bind_http(
    addr: SocketAddr,
) -> Result<(tokio::net::TcpListener, SocketAddr), DevServerError> {
    let bind_error = |source| DevServerError::Bind {
        kind: "http",
        addr,
        source,
    };
    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .map_err(bind_error)?;
    let resolved = listener.local_addr().map_err(bind_error)?;
    Ok((listener, resolved))
}

mod running;

#[cfg(test)]
mod tests;

pub use running::RunningServer;

use running::{initial_compile, spawn_accept_loop};
