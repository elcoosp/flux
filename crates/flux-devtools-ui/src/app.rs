//! gpui application entry point (spec §5.1) for the Flux DevTools desktop app.
//!
//! # Module layout (FLUX-088, split of the former 731-line monolith)
//!
//! This file is the façade — the module map, the action re-exports and the
//! [`run_app`] launcher (tokio runtime + WebSocket ingest loop + window open)
//! — and the per-responsibility modules keep the split invisible to every
//! consumer (`crate::app::X` paths are unchanged via the re-exports below):
//!
//! - [`actions`] — the keyboard/menu [`gpui::Action`] vocabulary.
//! - [`pane`] — the `devtools_pane!` pane-chrome macro.
//! - [`root`] — the [`DevToolsRoot`] state, constructor, keymap and action
//!   handlers.
//! - [`render`] — the root's [`Render`](gpui::Render) layout.

use std::sync::Arc;

use anyhow::Context as _;
use gpui::{AnyView, App, AppContext as _};
use gpui_component::{Root, TitleBar};

use gpui_platform::application;

use crate::state::DevToolsState;
use crate::wire_client::{DEFAULT_DEVTOOLS_PORT, connect, run_ingest_loop};

mod actions;
mod pane;
mod render;
mod root;

pub use actions::{FocusSearch, InspectSignal, JumpToLive, StepBack, StepForward, TogglePane};
use root::DevToolsRoot;

/// Launches the DevTools application.
///
/// Connects to the dev server's DevTools WebSocket endpoint in a background
/// task (see [`crate::wire_client`]) and opens the debugger window. The ingest
/// loop feeds telemetry into the shared [`DevToolsState`], which the views read
/// on every frame. Returns when the gpui run loop exits.
///
/// # Errors
///
/// Returns an error if the gpui application or the tokio runtime fails to
/// initialise. A failed WebSocket connection is logged and tolerated — the
/// window still opens and shows whatever telemetry it can receive (AGENTS.md:
/// never crash in prod).
pub fn run_app() -> anyhow::Result<()> {
    // The shared state is an `Arc` so the async ingest loop and the gpui views
    // both hold a cheap clone (the inner `RwLock`s make reads cheap).
    let state = Arc::new(DevToolsState::new());

    // Dedicated tokio runtime for the WebSocket I/O.
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .context("building DevTools tokio runtime")?;
    let ingest_state = state.clone();
    rt.spawn(async move {
        // Reconnect forever: the dev server (and its host) come and go as the
        // user edits / restarts `flux dev`. A single failed handshake or a
        // dropped socket must not kill telemetry permanently — retry with a
        // short backoff so the DevTools window reconnects on its own.
        let addr = format!("127.0.0.1:{DEFAULT_DEVTOOLS_PORT}");
        loop {
            match connect(&addr).await {
                Ok(stream) => {
                    if let Err(e) = run_ingest_loop(stream, ingest_state.clone()).await {
                        eprintln!("DevTools ingest loop ended: {e}");
                    }
                    // Socket closed: brief pause before reconnecting.
                    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
                }
                Err(e) => {
                    eprintln!("DevTools failed to connect to dev server ({e}); retrying");
                    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
                }
            }
        }
    });

    let ui_state = state.clone();
    application().run(move |cx: &mut App| {
        // gpui-component must be initialised before any of its components are
        // built (sets up theme + overlay globals).
        gpui_component::init(cx);

        let root = cx.new(|cx| DevToolsRoot::new(ui_state.clone(), cx));
        match cx.open_window(TitleBar::window_options(), move |window, cx| {
            cx.new(|cx| Root::new(AnyView::from(root.clone()), window, cx))
        }) {
            Ok(_handle) => {
                // Become a foreground app so the window is actually visible
                // (a binary launched from the terminal defaults to accessory
                // role and would otherwise show no window).
                cx.activate(true);
            }
            Err(e) => tracing::error!(%e, "failed to open DevTools window"),
        }
    });

    rt.shutdown_timeout(std::time::Duration::from_secs(1));
    Ok(())
}
