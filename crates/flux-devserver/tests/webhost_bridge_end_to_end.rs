//! FLUX-048 WebView escape hatch — pipeline end-to-end acceptance.
//!
//! Pins the row's contract at the compile-pipeline level: a project that
//! EMBEDS web content (`WebHost` with the `src` prop and the message-bridge
//! callback prop `onMessage`) and drives the page through the capability
//! surface (`WebView.evaluate` (12,2) / `WebView.sendMessage` (12,3)) must
//! compile through the real [`Pipeline`] — parse → type-check → lower —
//! exactly like any other framework capability.

use flux_devserver::Pipeline;

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/counter");

/// A project embedding a `WebHost` and calling the WebView bridge ops from a
/// handler. Before FLUX-048's language leg, `WebHost` was unbound in the
/// checker prelude and the bridge ops had no language surface to reach.
const WEBHOST_PROJECT: &str = r#"
compo WebViewer
    state lastMessage: String = ""

    Column(gap: 8.0) {
        WebHost(src: "https://example.com", onMessage: fn(msg: String) {
            lastMessage = msg
        })
        Button(text: "Ping page", onPress: fn() {
            WebView.evaluate("document.title")
            WebView.sendMessage("hello from flux")
        })
    }
"#;

/// The `WebHost` + bridge-capability project must compile end to end.
#[test]
fn webhost_bridge_project_compiles_end_to_end() {
    let mut p = Pipeline::new(ROOT, false);
    let path = format!("{ROOT}/main.flux");
    p.set_source(std::path::Path::new(&path), WEBHOST_PROJECT.to_string());
    let compiled = p
        .compile()
        .unwrap_or_else(|e| panic!("WebHost bridge project must compile: {}", e.message));
    assert!(
        matches!(compiled, flux_devserver::Compiled::Init(_)),
        "a fresh project compiles to an Init frame"
    );
}

/// The shipped reference example (`examples/web-viewer`) compiles through the
/// real pipeline from its own project root — the same fixture-root pattern
/// the native-notes e2e test uses.
#[test]
fn web_viewer_example_compiles_from_its_project_root() {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/web-viewer");
    let mut p = Pipeline::new(root, false);
    p.compile()
        .unwrap_or_else(|e| panic!("examples/web-viewer must compile: {}", e.message));
}
