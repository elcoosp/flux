//! File watching with debounce and frame coalescing (FLUX-019).
//!
//! `notify` events for `.flux` files are debounced (50 ms by default) so an
//! editor's write burst compiles once; the resulting frames are coalesced over a
//! 16 ms window before they go out on the wire.
//!
//! Split into single-responsibility modules (FLUX-088 slice 5): [`sources`]
//! carries the project source discovery/walk this watcher reloads from.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::{Duration, Instant};

use notify::{Event, EventKind, RecursiveMode, Watcher as _};

use crate::config::ServerConfig;
use crate::error::DevServerError;
use crate::pipeline::Compiled;
use crate::server::Shared;

pub(crate) use sources::collect_flux_sources;

mod sources;

/// The `.flux` source extension.
const FLUX_EXT: &str = "flux";

/// A running file watcher. Dropping it (or calling [`Watcher::stop`]) ends the
/// watch thread.
#[derive(Debug)]
pub(crate) struct Watcher {
    running: Arc<AtomicBool>,
}

impl Watcher {
    /// Starts watching `config.root()` recursively.
    ///
    /// # Errors
    ///
    /// Returns [`DevServerError::Watch`] when the root cannot be watched.
    pub(crate) fn spawn(
        config: &ServerConfig,
        shared: Arc<Shared>,
    ) -> Result<Self, DevServerError> {
        let root = config.root().to_path_buf();
        let watch_error = |e: notify::Error| DevServerError::Watch {
            root: root.display().to_string(),
            message: e.to_string(),
        };
        let (tx, rx) = channel::<notify::Result<Event>>();
        let mut watcher = notify::recommended_watcher(tx).map_err(watch_error)?;
        watcher
            .watch(&root, RecursiveMode::Recursive)
            .map_err(watch_error)?;

        let running = Arc::new(AtomicBool::new(true));
        let flag = Arc::clone(&running);
        let timing = Timing {
            debounce: config.debounce(),
            coalesce: config.coalesce(),
        };
        std::thread::spawn(move || {
            // `watcher` is moved in so the watch stays alive for the loop.
            let _watcher = watcher;
            watch_loop(&rx, &shared, &flag, timing);
        });
        Ok(Self { running })
    }

    /// Stops the watch thread.
    ///
    /// Sets the shared flag the loop polls; the thread exits within one
    /// `debounce` window (it may be blocked on `recv_timeout`).
    pub(crate) fn stop(&self) {
        self.running.store(false, Ordering::Relaxed);
    }
}

impl Drop for Watcher {
    /// Ensures the watch thread is signalled to stop when a `Watcher` is
    /// dropped without an explicit [`Watcher::stop`] call — the contract the
    /// type's own doc-comment promised but previously did not deliver.
    ///
    /// `RunningServer::drop` already calls `stop()`, so this is defensive:
    /// it covers a standalone `Watcher` (a test or a future caller) and keeps
    /// the doc-comment honest.
    fn drop(&mut self) {
        self.stop();
    }
}

/// The debounce and coalescing windows the watch loop runs with.
#[derive(Clone, Copy, Debug)]
struct Timing {
    /// Saves landing inside this window compile once.
    debounce: Duration,
    /// Frames produced inside this window ship as one batch.
    coalesce: Duration,
}

/// Debounces watch events, re-reads the changed sources, and recompiles.
fn watch_loop(
    rx: &Receiver<notify::Result<Event>>,
    shared: &Arc<Shared>,
    flag: &Arc<AtomicBool>,
    timing: Timing,
) {
    let mut pending: Vec<PathBuf> = Vec::new();
    let mut last_event: Option<Instant> = None;
    while flag.load(Ordering::Relaxed) && !shared.is_shutdown() {
        match rx.recv_timeout(timing.debounce) {
            Ok(Ok(event)) => {
                if is_source_change(&event) {
                    pending.extend(event.paths.into_iter().filter(|p| is_flux_source(p)));
                    last_event = Some(Instant::now());
                }
            }
            Ok(Err(error)) => tracing::warn!(%error, "WATCH_ERROR"),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                tracing::warn!("WATCH_DISCONNECTED");
                return;
            }
        }
        let settled = last_event.is_some_and(|t| t.elapsed() >= timing.debounce);
        if pending.is_empty() || !settled {
            continue;
        }
        reload(&mut pending, shared);
        last_event = None;
        // Coalescing window: a second save landing inside it is picked up by
        // the same compile pass.
        std::thread::sleep(timing.coalesce);
        compile_and_broadcast(shared);
    }
}

/// Re-reads every pending path into the pipeline's source snapshot, draining
/// `pending`.
fn reload(pending: &mut Vec<PathBuf>, shared: &Arc<Shared>) {
    pending.sort();
    pending.dedup();
    for path in pending.drain(..) {
        match std::fs::read_to_string(&path) {
            Ok(source) => shared.pipeline.lock().set_source(&path, source),
            Err(error) => {
                if error.kind() == std::io::ErrorKind::NotFound {
                    if let Some(file_id) = shared.pipeline.lock().file_id_for_path(&path) {
                        shared.pipeline.lock().remove_file(file_id);
                    }
                    tracing::info!(path = %path.display(), "deleted .flux file removed from pipeline");
                } else {
                    tracing::warn!(path = %path.display(), %error, "cannot read saved file");
                }
            }
        }
    }
}

/// Recompiles and ships the resulting frame. Returns whether a frame was sent.
///
/// On a compile failure an `Error` frame is shipped and the previous good tree
/// is retained — no `Delta` is produced (spec §D.12.3).
///
/// Audit H16: the frame is broadcast while the pipeline lock is still held so
/// that a Hello arriving between compile and broadcast cannot observe a stale
/// sequence (Init(new) then Delta(old→new)). The broadcast sender is
/// non-blocking (`broadcast::Sender::send` is synchronous and cheap), so it is
/// safe to call while holding the `parking_lot::Mutex`.
pub(crate) fn compile_and_broadcast(shared: &Arc<Shared>) -> bool {
    let mut pipeline = shared.pipeline.lock();
    let outcome = match pipeline.compile() {
        Ok(compiled) => Ok(compiled),
        Err(diagnostic) => {
            tracing::warn!(%diagnostic, "compile failed; retaining previous tree");
            Err(pipeline.error_frame(&diagnostic))
        }
    };
    let perf_json = compile_report(&pipeline, outcome.is_ok());
    // Round-21 fix: capture the refreshed DevTools SourceMap while the
    // pipeline lock is still held. The router was built once at startup from
    // the *pre-compile* pipeline, so without this its map stayed empty forever
    // and every enriched telemetry event resolved to "no source mapping".
    let refreshed_map = outcome.is_ok().then(|| pipeline.devtools_source_map());
    // Audit H16: broadcast the frame while the pipeline lock is still held
    // so a concurrent Hello cannot observe Init(new) then Delta(old→new).
    let sent = match &outcome {
        Ok(Compiled::Init(frame) | Compiled::Delta(frame)) | Err(frame) => {
            shared.broadcast(frame.clone());
            true
        }
        Ok(Compiled::Unchanged) => false,
    };
    drop(pipeline);
    if let Some(map) = refreshed_map {
        shared.devtools_router.lock().set_source_map(map);
    }
    // Broadcast the render-perf records to every subscribed DevTools client.
    // These are best-effort: a disconnected client is pruned by
    // `route_telemetry`.
    for json in &perf_json {
        shared.devtools_router.lock().route_telemetry(
            &flux_ir_serde::TelemetryEvent::perf_record(json.clone()),
            None,
        );
    }
    sent
}

/// The DevTools compile report: the perf records of a compile that
/// `succeeded`, nothing for a failed one (FLUX-026).
///
/// The bridge's `PerfRecord` batch is what every DevTools client — the VS Code
/// hot-reload status bar among them — reads as "a compile succeeded and its
/// patch was shipped". A failed compile retains the previous good tree, so the
/// pipeline's timings are still the *previous* compile's; re-broadcasting them
/// would report a reload that never happened. A failure is visible on the patch
/// channel alone (`Error` frame to the hosts).
fn compile_report(pipeline: &crate::pipeline::Pipeline, succeeded: bool) -> Vec<String> {
    if !succeeded {
        return Vec::new();
    }
    pipeline
        .perf_records()
        .into_iter()
        .filter_map(|record| record.to_json().ok())
        .collect()
}

/// Whether `event` is a content-affecting change (create / modify / remove).
fn is_source_change(event: &Event) -> bool {
    // Audit fix: `Access` events (open/close/read) come through as
    // `EventKind::Access(_)` on inotify — they fire whenever anything opens
    // or reads the file (`ls`, LSP polls, editor temp reads). A read-only
    // access must not trigger a recompile, so we filter Access out and only
    // accept content-affecting kinds.
    match event.kind {
        EventKind::Access(_) => false,
        EventKind::Create(_) | EventKind::Modify(_) | EventKind::Remove(_) => true,
        _ => false,
    }
}

/// Whether `path` is a `.flux` source file.
fn is_flux_source(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()) == Some(FLUX_EXT)
}
