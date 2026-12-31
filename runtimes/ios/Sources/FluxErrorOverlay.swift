//  FluxErrorOverlay.swift
//  The Flux on-device overlay family, split out of FluxAppMain.swift (FLUX-088):
//  the unified error overlay, and the FR-017 reconnecting banner. Pure
//  presentation; the app shell stays in FluxAppMain.swift.

import SwiftUI
import FluxHost

/// The unified on-device error overlay (FLUX-028 / FLUX-075 / ADR-0057).
///
/// One visual language for every fault the runtime can surface — a VM fault
/// (`.vm`), a wire/protocol fault (`.wire`), a runtime capability error
/// (`.capability`/`.runtime`), or a server compile/type error (`.compile`/
/// `.server`/`.parse`/`.type`). The executor collapses `VmError` and
/// `ServerError` into a single `FluxError` (carrying an ADR-0057 source
/// excerpt); this view is pure presentation and never guesses at the cause.
///
/// What the card says is decided by `FluxError.overlayModel` (FluxHost): the
/// title, the what/why/how message, the `path:line:col` location, the cited
/// source line with a `^` caret under the column, and the dispatch stack. This
/// view only lays those strings out, so the content is pinned by tests without a
/// window (`runtimes/ios/Tests/ErrorOverlayTests.swift`) and stays identical to
/// the Android `ErrorOverlay`, which renders the same model.
///
/// Visual spec (shared with the Android `ErrorOverlay`, ADR-0057 §2):
/// - a colored accent bar keyed by severity (fatal = red, fault = amber),
/// - a one-line title = kind + short label,
/// - the human message (what/why/how),
/// - `path:line:col` when a source is known,
/// - the cited source line in monospace with a `^` caret under the column,
/// - a formatted dispatch stack when call sites are available.
///
/// Fatal compile/type/parse errors render top-anchored (the tree they would
/// have replaced is gone); VM/wire/runtime faults render as a bottom-anchored
/// material card that keeps the last good tree on screen (Appendix E §E.6).
/// Not gated on `DEBUG` — see `FluxHost/ErrorOverlay.swift` for why.
struct FluxErrorOverlay: View {
    let error: FluxError

    /// The content this view renders for `error`.
    var model: FluxErrorOverlayModel { error.overlayModel }

    /// The accent color keyed by fault kind: recoverable runtime faults are
    /// amber, everything that blanks or corrupts the tree is red.
    private var accent: Color {
        switch error.kind {
        case .runtime, .capability, .wire: return .orange
        case .compile, .parse, .type, .server, .vm, .invalidFrame, .invalidDispatch: return .red
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            header
            Text(model.message)
                .font(.subheadline)
                .foregroundStyle(.primary)
                .textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true)
            if let location = model.location {
                Text(location)
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .textSelection(.enabled)
            }
            if let snippet = model.snippet {
                snippetBlock(snippet)
            }
            if !model.callSites.isEmpty {
                stackBlock
            }
        }
        .padding(14)
        .background(.thinMaterial, in: RoundedRectangle(cornerRadius: 14, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 14, style: .continuous)
                .stroke(accent.opacity(0.5), lineWidth: 1)
        )
        .padding()
        .frame(maxWidth: .infinity, alignment: model.isFatal ? .top : .bottom)
    }

    /// The accent bar plus the title and the uppercase kind label.
    private var header: some View {
        HStack(alignment: .top, spacing: 10) {
            RoundedRectangle(cornerRadius: 4)
                .fill(accent)
                .frame(width: 4)
            VStack(alignment: .leading, spacing: 2) {
                Text(model.title)
                    .font(.headline)
                    .foregroundStyle(.primary)
                Text(model.kindLabel)
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .textCase(.uppercase)
            }
            Spacer(minLength: 0)
        }
    }

    /// The cited source line in monospace with the caret line under it.
    private func snippetBlock(_ snippet: FluxOverlaySnippet) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(snippet.line)
                .font(.system(.caption, design: .monospaced))
                .textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true)
            if let caret = snippet.caret {
                Text(caret)
                    .font(.system(.caption, design: .monospaced))
                    .foregroundStyle(.red)
            }
        }
    }

    /// The formatted stack through handler dispatch, newest frame first as given.
    private var stackBlock: some View {
        VStack(alignment: .leading, spacing: 2) {
            ForEach(Array(model.callSites.enumerated()), id: \.offset) { _, site in
                Text(site)
                    .font(.caption2)
                    .foregroundStyle(.secondary)
                    .textSelection(.enabled)
            }
        }
    }
}

/// FR-017 "Reconnecting…" banner shown while the dev-server socket is down.
/// Reuses the error-overlay's material styling so the two banners read as one
/// family; it is informational (amber) rather than a fault (red).
struct ReconnectingOverlay: View {
    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            Text("Flux")
                .font(.headline)
            Text("Reconnecting…")
                .font(.subheadline)
        }
        .padding()
        .background(.thinMaterial)
        .cornerRadius(12)
        .padding()
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .bottom)
    }
}
