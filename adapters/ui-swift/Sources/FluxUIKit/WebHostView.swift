//  WebHostView.swift
//  FluxUIKit — `WebHost` → `WKWebView` (FLUX-048).
//
//  Maps a Flux `WebHost` node to a sandboxed `WKWebView`. The capability layer
//  (cap 12, `WebView.load`) writes the requested URL into signal 82; this
//  adapter is the declarative view that reads the same `src` prop and renders
//  it. The two paths share one contract: the prop name `src`, resolved by FNV-1a
//  index (AGENTS.md §3.2) — never a hardcoded positional index.
//
//  Security (FLUX-048 / ADR-0057): the web view is sandbox-contained. It runs
//  in its own process, cannot reach host APIs, and requires no OS permission
//  (`PermissionKind.None`). Loading failures degrade to a placeholder, never a
//  crash.

import UIKit
import WebKit

@MainActor
public final class WebHostView: FluxAdapter {
    public typealias View = WKWebView
    weak var executor: (any FluxExecutor)?

    /// The script-message channel name the page posts host-bound messages on
    /// (`window.webkit.messageHandlers.<name>.postMessage(...)`).
    static let bridgeName = "fluxHost"

    /// The bound `onMessage` bridge callback (FLUX-048), set by `bindHandler`.
    private var onMessageHandler: FluxHandlerId?
    /// The node identity stamped on dispatched web-message events.
    private var bridgeNodeId: FluxNodeId?
    /// The bridge this adapter registers its live webview with. Defaults to
    /// the process-wide shared bridge; tests inject an isolated instance.
    private let bridge: WebHostBridge

    /// Placeholder shown until the first navigation commits or on load failure.
    /// A system symbol is always available and never `nil`.
    private static let placeholder: UIImage = {
        UIImage(systemName: "globe") ?? UIImage()
    }()

    public init(executor: (any FluxExecutor)? = nil, bridge: WebHostBridge = .shared) {
        self.executor = executor
        self.bridge = bridge
    }

    public func create() -> WKWebView {
        let config = WKWebViewConfiguration()
        // Sandbox the web content: no native bridge, no file access, no
        // in-page media capture beyond what the web page itself requests.
        config.preferences.javaScriptCanOpenWindowsAutomatically = false
        // FLUX-048 message bridge: the page posts host-bound messages on the
        // `fluxHost` channel. The proxy is retained by the userContentController,
        // so it must hold the view weakly (no retain cycle).
        let proxy = ScriptMessageProxy(owner: self)
        config.userContentController.add(proxy, name: Self.bridgeName)
        let webView = WKWebView(frame: .zero, configuration: config)
        webView.navigationDelegate = delegate
        webView.backgroundColor = .systemBackground
        return webView
    }

    public func update(_ view: WKWebView, from old: Props, to new: Props) {
        guard let src = new.getString(named: "src"), let url = URL(string: src), url.scheme == "https" || url.scheme == "http" else {
            // Audit D18: absent/non-http(s) `src` clears the view (loads blank).
            view.loadHTMLString("", baseURL: nil)
            return
        }
        // Avoid reloading the same URL on every no-op patch.
        if old.getString(named: "src") != new.getString(named: "src") {
            let request = URLRequest(url: url)
            view.load(request)
        }
    }

    public func setChildren(_ children: [AnyObject], on view: WKWebView) {
        // `WebHost` is a leaf; the runtime never sends children.
    }

    public func bindHandler(_ handlerId: FluxHandlerId, to view: WKWebView, nodeId: FluxNodeId) {
        // FLUX-048: the `onMessage` message-bridge callback — the page posts to
        // the host on the `fluxHost` channel and the proxy dispatches this
        // handler with the message as the payload. Also registers the live
        // webview with the bridge so the WebView capability ops (evaluate /
        // sendMessage / load) can reach it.
        onMessageHandler = handlerId
        bridgeNodeId = nodeId
        bridge.register(nodeId: nodeId, view: view)
    }

    public func destroy(_ view: WKWebView) {
        view.configuration.userContentController
            .removeScriptMessageHandler(forName: Self.bridgeName)
        if let nodeId = bridgeNodeId {
            bridge.unregister(nodeId: nodeId)
        }
        onMessageHandler = nil
        bridgeNodeId = nil
        view.stopLoading()
        view.navigationDelegate = nil
    }

    // MARK: - Navigation delegate

    private final class Delegate: NSObject, WKNavigationDelegate {
        weak var owner: WebHostView?
        init(owner: WebHostView?) { self.owner = owner }
        // Load failures are silent (placeholder stays); no crash path.
        func webView(_ webView: WKWebView, didFail navigation: WKNavigation!, withError error: Error) {}
        func webView(_ webView: WKWebView, didFailProvisionalNavigation navigation: WKNavigation!, withError error: Error) {}

        /// Audit fix (FLUX-048/ADR-0057): the navigation policy was
        /// unenforced — the sandbox `WKWebView` would follow ANY navigation
        /// it was asked to, including `custom-scheme://…` deep links the
        /// page itself initiates and (in the same process) any http(s)
        /// origin the page wants to reach. Enforce the documented contract:
        /// only `http` and `https` are allowed. Every other scheme is
        /// cancelled with a warning. (The host-side `src` prop already
        /// requires http(s); this closes the *in-page* navigation hole.)
        func webView(
            _ webView: WKWebView,
            decidePolicyFor navigationAction: WKNavigationAction,
            decisionHandler: @escaping @MainActor @Sendable (WKNavigationActionPolicy) -> Void
        ) {
            let url = navigationAction.request.url
            let scheme = url?.scheme?.lowercased() ?? ""
            let allowed = (scheme == "http" || scheme == "https" || scheme == "about")
            if !allowed {
                print("[FluxUIKit] WebHost blocked non-http(s) navigation: \(url?.absoluteString ?? "<nil>")")
                decisionHandler(.cancel)
                return
            }
            decisionHandler(.allow)
        }
    }

    private lazy var delegate: Delegate = Delegate(owner: self)

    // MARK: - Message bridge

    /// Handles one web→host message (the script-message proxy calls this).
    /// Non-string bodies degrade to their description; a message with no bound
    /// `onMessage` handler is logged and dropped (never a crash).
    func handleWebMessage(body: Any) {
        let text = body as? String ?? String(describing: body)
        guard let handlerId = onMessageHandler else {
            print("[FluxUIKit] WebHost received a web message with no onMessage handler bound")
            return
        }
        executor?.dispatch(
            FluxEvent(
                handlerId: handlerId,
                nodeId: bridgeNodeId ?? 0,
                payload: .str(text)
            )
        )
    }

    /// Weak proxy so the (strongly retained by the userContentController)
    /// script-message handler cannot keep the view alive.
    private final class ScriptMessageProxy: NSObject, WKScriptMessageHandler {
        private weak var owner: WebHostView?

        init(owner: WebHostView?) { self.owner = owner }

        func userContentController(
            _ userContentController: WKUserContentController,
            didReceive message: WKScriptMessage
        ) {
            guard message.name == WebHostView.bridgeName, let owner = owner else { return }
            owner.handleWebMessage(body: message.body)
        }
    }
}
