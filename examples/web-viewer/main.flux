// main.flux — the FLUX-048 WebView escape-hatch reference app.
//
// This is the USER half of the webview story the row pins: a project EMBEDS
// web content with `WebHost` (the `src` prop carries a URL; the `onMessage`
// callback prop receives messages the page posts to the host) and drives the
// page through the `WebView` capability — `evaluate` (12,2) runs JS in the
// page, `sendMessage` (12,3) posts to the host↔web bridge, `load` (12,1)
// navigates. The native hosts mount a sandboxed WKWebView / android.webkit
// .WebView behind the same node kind; the bridge ops resolve through the
// injected native-capability seam on each host (FLUX-045 pattern).
//
// Page-side bridge contract (both hosts): the page calls
// `window.webkit.messageHandlers.fluxHost.postMessage(<string>)` (iOS) or
// `window.fluxHost.postMessage(<string>)` (Android) to reach the app — the
// host fires the node's `onMessage` handler with that string as the payload —
// and the host delivers `WebView.sendMessage` payloads to the
// `window.fluxOnHostMessage(<string>)` hook when the page installs one.

compo WebViewer
    state lastMessage: String = ""
    state pageUrl: String = "https://example.com"

    Column gap: 12.0
        Text text: "last message: {lastMessage}"
        WebHost(
            src: pageUrl,
            onMessage: fn(msg: String) { lastMessage = msg },
        )
        Button text: "Ask page title", onPress: fn() {
            WebView.evaluate("document.title")
            WebView.sendMessage("please report your title")
        }
        Button text: "Reload", onPress: fn() {
            WebView.load(pageUrl)
        }
