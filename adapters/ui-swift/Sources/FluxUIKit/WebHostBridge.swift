//  WebHostBridge.swift
//  FluxUIKit — the live-webview registry the WebView capability ops consult.
//
//  FLUX-048: the `WebView` capability ops (`load` (12,1) / `evaluate` (12,2) /
//  `sendMessage` (12,3)) need the LIVE web content view, which is owned by the
//  `WebHost` adapter (WebKit layer), while the capability registry lives in the
//  platform shell (`IOSNativeCapabilityHost`). The bridge is the seam between
//  them: every mounted `WebHost` registers its sandboxed `WKWebView` here under
//  its node id (and becomes the "primary" web content), and the shell resolves
//  capability calls against that view.
//
//  Process-wide singleton (like `ImageCache.shared`): there is exactly one
//  live web-content surface per host process. Capability calls carry no node
//  target, so ops act on the most recently mounted `WebHost` — the MLP
//  documents that a project with several `WebHost` nodes drives the latest
//  one imperatively.
//
//  Bridge contract (page side, both hosts):
//  - web → host: the page posts `window.webkit.messageHandlers.fluxHost
//    .postMessage(<string>)` (iOS) / `window.fluxHost.postMessage(<string>)`
//    (Android `@JavascriptInterface`); the host dispatches the node's bound
//    `onMessage` handler with the message as the payload.
//  - host → web: the host evaluates `window.fluxOnHostMessage(<json-string>)`
//    — a hook the page defines when it wants to receive host messages.

import Foundation
import WebKit

@MainActor
public final class WebHostBridge {
    /// The process-wide live-web-content surface.
    public static let shared = WebHostBridge()

    /// Weak boxes so the registry never keeps a torn-down view alive.
    private final class WeakBox {
        weak var view: WKWebView?
        init(view: WKWebView?) { self.view = view }
    }

    private var webViews: [FluxNodeId: WeakBox] = [:]
    private var lastMounted: FluxNodeId?

    init() {}

    /// Registers `view` under `nodeId` and marks it the primary web content.
    /// Called by `WebHostView.bindHandler` when the reconciler mounts the node.
    func register(
        nodeId: FluxNodeId,
        view: WKWebView
    ) {
        webViews[nodeId] = WeakBox(view: view)
        lastMounted = nodeId
    }

    /// Drops the registration for `nodeId` (called from `WebHostView.destroy`).
    func unregister(nodeId: FluxNodeId) {
        webViews[nodeId] = nil
        if lastMounted == nodeId { lastMounted = nil }
    }

    /// The live web content the capability ops act on, or `nil` when no
    /// `WebHost` is mounted.
    public func primaryWebView() -> WKWebView? {
        guard let id = lastMounted, let box = webViews[id] else { return nil }
        return box.view
    }

    /// Runs `script` in the live page; `completion` receives the JS result
    /// string (`nil` when nothing is mounted, the script failed, or the result
    /// is not a string). The completion runs on the main actor.
    public func evaluate(
        _ script: String,
        completion: @escaping @MainActor @Sendable (String?) -> Void
    ) {
        Task { @MainActor in
            completion(await evaluateAwaiting(script))
        }
    }

    /// The async form of `evaluate` — the WebView capability's async resolver
    /// (FLUX-048) awaits it to settle the result cell.
    public func evaluateAwaiting(_ script: String) async -> String? {
        guard let webView = primaryWebView() else { return nil }
        let result = (try? await webView.evaluateJavaScript(script)) ?? nil
        return result as? String
    }

    /// Navigates the live page: an http(s) URL loads remotely; other text loads
    /// as html (the `src` contract — a URL or an html string).
    public func load(_ src: String) {
        guard let webView = primaryWebView() else { return }
        if let url = URL(string: src), url.scheme == "http" || url.scheme == "https" {
            webView.load(URLRequest(url: url))
        } else {
            webView.loadHTMLString(src, baseURL: nil)
        }
    }

    /// Delivers `message` to the live page by invoking the page-side
    /// `window.fluxOnHostMessage(<json>)` hook (no-op when nothing is mounted).
    public func post(_ message: String) {
        guard let webView = primaryWebView() else { return }
        guard let literal = Self.jsonStringLiteral(message) else { return }
        Task { @MainActor in
            _ = try? await webView
                .evaluateJavaScript("window.fluxOnHostMessage && window.fluxOnHostMessage(\(literal))")
        }
    }

    /// Encodes `message` as a quoted, escaped JSON string literal — safe to
    /// inline in an `evaluateJavaScript` snippet, however hostile the payload.
    static func jsonStringLiteral(_ message: String) -> String? {
        let data = try? JSONEncoder().encode(message)
        return data.flatMap { String(data: $0, encoding: .utf8) }
    }
}
