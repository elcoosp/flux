// web.flux — `WebHost` adapter compo (FLUX-048, the WebView escape hatch).
//
// Embeds external web content. The `src` prop carries a URL (http/https) or an
// html string; the `onMessage` prop is the message-bridge callback — the page
// posts `window.webkit.messageHandlers.fluxHost.postMessage(<string>)` (iOS) /
// `window.fluxHost.postMessage(<string>)` (Android) and the host fires
// `onMessage` with the message string as the handler payload. The host drives
// the page through the `WebView` capability (`load`/`evaluate`/`sendMessage`,
// stdlib/capabilities.flux); host → web messages arrive on the page-side
// `window.fluxOnHostMessage(<string>)` hook.
//
// Native rendering: sandboxed `WKWebView` (iOS) / `android.webkit.WebView`
// (Android, mounted through the platform's own `AndroidView` wrapper). The dev
// host maps the same node kind through the `WebHostView` / `WebViewAdapter`
// adapter kits (ADR-0047 contract).

compo WebHost(
  src: String,
  onMessage: Handler,
)
  // Adapter leaf — native rendering defined by FLUX-048.
