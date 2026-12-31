//  ErrorOverlay.swift
//  FLUX-028 (LANE-O, Phase 3) — the on-device error overlay's content, derived
//  from the unified `FluxError` (PRD-K + ADR-0057).
//
//  The overlay itself is the SwiftUI `FluxErrorOverlay` in the app shell
//  (`runtimes/ios/Sources/FluxErrorOverlay.swift`); this file decides *what* it
//  shows for a fault — the message, the highlighted `.flux` range (`path:line:col`
//  plus the cited line and a `^` caret under the column) and the stack through
//  handler dispatch — so that decision is Foundation-only and testable without a
//  window. The Android mirror is `dev.flux.host.ErrorOverlayModel`
//  (`runtimes/android/host/.../host/ErrorOverlayModel.kt`); both hosts render
//  the same strings for the same error (ADR-0057 §2, one visual language).
//
//  Per AGENTS.md Appendix E §E.6 an overlay is a native view, never a webview,
//  and never a crash. It is deliberately NOT gated on `DEBUG`: the executor
//  reports malformed frames and undecodable handlers in every configuration
//  (audit H5), and ADR-0057 §4 requires a host that cannot decode a frame to
//  refuse with a red banner rather than mis-decode, so the overlay must be able
//  to appear in a release build of the dev host app too. A codegen'd release
//  app carries no VM and no executor at all (AGENTS.md §0.1).

import Foundation

/// The cited source line plus the caret line that marks the offending column.
public struct FluxOverlaySnippet: Equatable, Sendable {
    /// The cited source line, exactly as the server trimmed it.
    public let line: String
    /// Spaces followed by `^`, positioned under the cited column. `nil` when the
    /// column is unknown (0).
    public let caret: String?

    /// Creates a snippet with its caret.
    /// - Parameters:
    ///   - line: the cited source line.
    ///   - caret: the caret line, or `nil` when the column is unknown.
    public init(line: String, caret: String?) {
        self.line = line
        self.caret = caret
    }
}

/// The content the on-device error overlay renders for one `FluxError`.
///
/// Built with ``FluxError/overlayModel``; the SwiftUI overlay is a thin renderer
/// over these fields, so a test can pin what a developer will see without a
/// window (the FLUX-028 acceptance assertion).
public struct FluxErrorOverlayModel: Equatable, Sendable {
    /// Human title keyed by the fault kind, e.g. `Flux VM fault`.
    public let title: String
    /// The wire taxonomy label, e.g. `VmError`.
    public let kindLabel: String
    /// The what/why/how message, authored server-side (PRD-K §3.11).
    public let message: String
    /// `path:line:col` when the server shipped an excerpt, else
    /// `file <id>:<line>:<col>` for a bare span, else `nil` (no source known).
    public let location: String?
    /// The cited source line and caret, when the server shipped an excerpt.
    public let snippet: FluxOverlaySnippet?
    /// The formatted stack through handler dispatch, when the fault carried one.
    public let callSites: [String]
    /// Whether the fault replaces the tree (compile/parse/type/server) rather
    /// than sitting over the last good tree (Appendix E §E.6).
    public let isFatal: Bool

    /// Creates an overlay model field by field.
    /// - Parameters:
    ///   - title: human title keyed by the fault kind.
    ///   - kindLabel: the wire taxonomy label.
    ///   - message: the what/why/how message.
    ///   - location: the cited location, or `nil` when no source is known.
    ///   - snippet: the cited source line and caret, or `nil`.
    ///   - callSites: the formatted dispatch stack.
    ///   - isFatal: whether the fault replaces the tree.
    public init(
        title: String,
        kindLabel: String,
        message: String,
        location: String?,
        snippet: FluxOverlaySnippet?,
        callSites: [String],
        isFatal: Bool
    ) {
        self.title = title
        self.kindLabel = kindLabel
        self.message = message
        self.location = location
        self.snippet = snippet
        self.callSites = callSites
        self.isFatal = isFatal
    }
}

extension FluxError {
    /// The content the on-device overlay renders for this fault.
    ///
    /// A server-computed excerpt (ADR-0057) wins over the bare span because it
    /// carries the resolved path and a real `line:col`; a bare span is rendered
    /// as `file <id>:<line>:<col>` and an error with neither shows no location.
    public var overlayModel: FluxErrorOverlayModel {
        FluxErrorOverlayModel(
            title: Self.title(for: kind),
            kindLabel: kind.rawValue,
            message: message,
            location: Self.location(for: self),
            snippet: Self.snippet(for: excerpt),
            callSites: callSites,
            isFatal: Self.fatalKinds.contains(kind)
        )
    }

    /// Kinds that replace the tree rather than overlaying the last good one.
    private static let fatalKinds: Set<FluxErrorKind> = [.parse, .type, .compile, .server]

    /// The human title for a fault kind.
    private static func title(for kind: FluxErrorKind) -> String {
        switch kind {
        case .compile, .parse, .type, .server: return "Flux compile error"
        case .vm: return "Flux VM fault"
        case .runtime: return "Flux runtime error"
        case .capability: return "Flux capability error"
        case .wire: return "Flux wire error"
        case .invalidFrame: return "Flux frame error"
        case .invalidDispatch: return "Flux dispatch error"
        }
    }

    /// The `path:line:col` (or bare-span) location for an error, if any source is known.
    private static func location(for error: FluxError) -> String? {
        if let excerpt = error.excerpt {
            return "\(excerpt.path):\(excerpt.line):\(excerpt.column)"
        }
        if let span = error.span {
            return "file \(span.fileID):\(span.line):\(span.column)"
        }
        return nil
    }

    /// The cited line plus caret for an excerpt, clamping the caret to the line.
    private static func snippet(for excerpt: FluxErrorExcerpt?) -> FluxOverlaySnippet? {
        guard let excerpt else { return nil }
        guard excerpt.column > 0 else { return FluxOverlaySnippet(line: excerpt.snippet, caret: nil) }
        let pad = max(0, min(Int(excerpt.column), excerpt.snippet.count) - 1)
        return FluxOverlaySnippet(line: excerpt.snippet, caret: String(repeating: " ", count: pad) + "^")
    }
}
