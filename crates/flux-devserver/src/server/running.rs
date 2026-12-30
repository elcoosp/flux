//! Server lifecycle: the initial compile, the TCP accept loop, and the
//! [`RunningServer`] guard that shuts the listener down on drop.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use tokio::net::TcpListener;
use tokio::task::JoinHandle;

use crate::dispatch::NodeSignalDeps;
use crate::server::Shared;
use crate::server::session;
use crate::watch::Watcher;

pub(super) fn initial_compile(shared: &Arc<Shared>) {
    let (perf_json, refreshed_map) = {
        let mut pipeline = shared.pipeline.lock();
        let mut refreshed_map = None;
        match pipeline.compile() {
            Ok(_) => {
                // Round-21 fix: the router was built from the pipeline BEFORE
                // this first compile, so its SourceMap was empty forever and
                // every DevTools telemetry enrichment resolved to "no source
                // mapping". Capture the map from the freshly compiled tree and
                // install it on the router below.
                refreshed_map = Some(pipeline.devtools_source_map());
                tracing::info!("initial compile succeeded");
            }
            Err(diagnostic) => {
                tracing::warn!(%diagnostic, "initial compile failed; serving no tree until fixed");
            }
        }
        // Capture the render-perf records from the initial compile so DevTools
        // shows the flamegraph even before the first file edit (FLUX-059).
        let perf_json = pipeline
            .perf_records()
            .into_iter()
            .filter_map(|r| r.to_json().ok())
            .collect::<Vec<String>>();
        (perf_json, refreshed_map)
    };
    if let Some(map) = refreshed_map {
        shared.devtools_router.lock().set_source_map(map);
    }
    for json in &perf_json {
        shared.devtools_router.lock().route_telemetry(
            &flux_ir_serde::TelemetryEvent::perf_record(json.clone()),
            None,
        );
    }
}

/// Spawns the asynchronous accept loop; each accepted socket is upgraded and
/// driven by its own `tokio::spawn`ed session task, so one slow client cannot
/// stall the loop or any other session (brittleness issue 6).
pub(super) fn spawn_accept_loop(listener: TcpListener, shared: Arc<Shared>) -> JoinHandle<()> {
    tokio::spawn(async move {
        while !shared.is_shutdown() {
            match listener.accept().await {
                Ok((stream, peer)) => {
                    let shared = Arc::clone(&shared);
                    tokio::spawn(async move {
                        if let Err(error) = session::serve_client(stream, shared).await {
                            tracing::debug!(%peer, %error, "client session ended");
                        }
                    });
                }
                Err(error) => {
                    // A per-connection accept failure (e.g. the peer vanished
                    // between the SYN and the accept) must not kill the loop.
                    tracing::warn!(%error, "accept failed");
                }
            }
        }
    })
}

/// A running dev server: bound addresses plus the shutdown switch.
///
/// Dropping the handle stops the server, as does [`RunningServer::shutdown`].
#[derive(Debug)]
pub struct RunningServer {
    pub(crate) shared: Arc<Shared>,
    pub(crate) ws_addr: SocketAddr,
    pub(crate) http_addr: SocketAddr,
    pub(crate) devtools_addr: SocketAddr,
    pub(crate) root: PathBuf,
    pub(crate) tasks: Vec<JoinHandle<()>>,
    pub(crate) watcher: Watcher,
}

impl RunningServer {
    /// The bound WebSocket patch-channel address.
    #[must_use]
    pub fn ws_addr(&self) -> SocketAddr {
        self.ws_addr
    }

    /// The bound HTTP asset-server address.
    #[must_use]
    pub fn http_addr(&self) -> SocketAddr {
        self.http_addr
    }

    /// The bound DevTools WebSocket address (`:7333`, spec §4.1).
    #[must_use]
    pub fn devtools_addr(&self) -> SocketAddr {
        self.devtools_addr
    }

    /// The watched project root.
    #[must_use]
    pub fn root(&self) -> &std::path::Path {
        &self.root
    }

    /// Signals every task to stop and aborts the listeners.
    pub fn shutdown(self) {
        self.stop();
    }

    fn stop(&self) {
        self.shared.shutdown.store(true, Ordering::Relaxed);
        self.watcher.stop();
        for task in &self.tasks {
            task.abort();
        }
        tracing::info!("flux dev server stopped");
    }

    /// Ships `frame` to every connected host. Exposed for the CLI's manual
    /// rebuild command.
    pub fn broadcast(&self, frame: Vec<u8>) {
        self.shared.broadcast(frame);
    }

    /// Recompiles the project and ships the resulting frame, mirroring what a
    /// file save does. Returns whether a frame was shipped.
    pub fn rebuild(&self) -> bool {
        crate::watch::compile_and_broadcast(&self.shared)
    }

    /// Whether the pipeline currently holds a good tree.
    #[must_use]
    pub fn has_tree(&self) -> bool {
        self.shared.pipeline.lock().has_tree()
    }

    /// Injects the per-node `signal_deps` the server's minimal-patch index is
    /// built from (ADR-0027 Phase 2). Exposed for the file-watch path and for
    /// integration tests; in production FA-IRWIRE will populate this directly
    /// from the lowered IR.
    pub fn set_signal_deps(&self, deps: Option<Vec<NodeSignalDeps>>) {
        self.shared.pipeline.lock().set_signal_deps(deps);
    }
}

impl Drop for RunningServer {
    fn drop(&mut self) {
        self.stop();
    }
}
