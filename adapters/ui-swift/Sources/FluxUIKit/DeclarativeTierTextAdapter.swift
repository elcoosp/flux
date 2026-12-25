//  DeclarativeTierTextAdapter.swift
//  FluxUIKit — the ADR-0048 Phase-1 declarative SwiftUI dev-tier prototype.

import SwiftUI
import UIKit

/// The ADR-0048 Phase-1 declarative dev-tier prototype for `Text` (FLUX-065).
///
/// The unified-tier doctrine (AGENTS.md §0.2, Axis 2) asks whether the iOS dev
/// tier should converge onto declarative SwiftUI the way Android converged onto
/// Compose, and ADR-0048 gates that port on measurement. This adapter is the
/// measurement object: the same `FluxAdapter` lifecycle and the same `Props`
/// contract (Appendix F) as `TextAdapter`, but the view is *derived* from an
/// observable model by SwiftUI instead of being mutated imperatively
/// (`UILabel.text = …`). A prop write is the entire mutation path — the
/// published-property write inside `update(_:from:to:)` — and the next
/// composed frame re-derives the body from the model.
///
/// **Prototype, not a port.** It is deliberately limited to one primitive
/// (`Text`) and deliberately not installed by default: the host
/// `AdapterRegistry` only builds it when its `declarativeTextTier` flag is
/// set, so the imperative tier keeps shipping unchanged until the ADR-0048
/// decision is made from the FLUX-066 harness numbers. It renders the same
/// props as `TextAdapter` — `text`, `font`, `size` (via the `Font` record),
/// `color`, `alignment`, `maxLines` — read by name in the shared FNV-1a prop
/// index space (AGENTS.md §3.2), plus the FLUX-044 accessibility props.
@MainActor
public final class DeclarativeTextAdapter: FluxAdapter {
    public typealias View = UIView

    /// The observable model the SwiftUI body derives from. Kept on the
    /// adapter (one per node — the registry produces a fresh adapter per
    /// node), so a prop write and its re-render touch exactly this node.
    let model = DeclarativeTextModel()

    /// The hosting controller that bridges the SwiftUI body into the UIKit
    /// view tree. Retained here because the controller must outlive its
    /// `view` for SwiftUI to keep observing the model.
    private var host: UIHostingController<DeclarativeTextSwiftUIView>?

    weak var executor: (any FluxExecutor)?

    public init(executor: (any FluxExecutor)? = nil) { self.executor = executor }

    public func create() -> UIView {
        let controller = UIHostingController(rootView: DeclarativeTextSwiftUIView(model: model))
        controller.view.backgroundColor = .clear
        host = controller
        return controller.view
    }

    public func update(_ view: UIView, from old: Props, to new: Props) {
        // The whole mutation is a published-property write; SwiftUI re-derives
        // the body from the model on the next composed frame (ADR-0048 Axis 1,
        // in-place prop observation). Missing props fall back to `old` and
        // then to defaults, matching `TextAdapter`'s degradation contract.
        model.text = new.getString(named: "text") ?? old.getString(named: "text") ?? ""
        model.font = new.getRecord(named: "font").flatMap(FluxFount.init(record:))
            ?? old.getRecord(named: "font").flatMap(FluxFount.init(record:))
        model.color = new.getRecord(named: "color").flatMap(FluxColor.init(record:))
            ?? old.getRecord(named: "color").flatMap(FluxColor.init(record:))
        model.alignment = new.getRecord(named: "alignment").flatMap(FluxAlignment.init(record:))
            ?? old.getRecord(named: "alignment").flatMap(FluxAlignment.init(record:))
        model.maxLines = new.getInt(named: "maxLines").map(Int.init)
            ?? old.getInt(named: "maxLines").map(Int.init)
        // FLUX-044: surface host-render-only a11y props onto the hosting view.
        applyAccessibility(new, to: view)
    }

    public func setChildren(_ children: [AnyObject], on view: UIView) {
        // `Text` is a leaf; the runtime never sends children.
    }

    public func bindHandler(_ handlerId: FluxHandlerId, to view: UIView, nodeId: FluxNodeId) {
        // `Text` has no handlers.
    }

    public func destroy(_ view: UIView) {
        host = nil
    }
}

/// The observable props state behind `DeclarativeTextSwiftUIView`.
///
/// Fields are optionals carrying the adapter-layer value types (`FluxFount`,
/// `FluxColor`, `FluxAlignment`) so `nil` means "prop absent — render the
/// default", the same degradation the imperative tier encodes implicitly.
@MainActor
final class DeclarativeTextModel: ObservableObject {
    /// The `text` prop (required; empty until the first `update`).
    @Published var text: String = ""
    /// The `font` record, decoded; `nil` renders the 14pt system default.
    @Published var font: FluxFount?
    /// The `color` record, decoded; `nil` renders the label's default color.
    @Published var color: FluxColor?
    /// The `alignment` record, decoded; `nil` renders leading.
    @Published var alignment: FluxAlignment?
    /// The `maxLines` prop; `nil` means unlimited.
    @Published var maxLines: Int?
}

/// The SwiftUI body of the declarative `Text` tier — derived from the model,
/// never written to.
struct DeclarativeTextSwiftUIView: View {
    @ObservedObject var model: DeclarativeTextModel

    var body: some View {
        SwiftUI.Text(model.text)
            .font(model.font.map(switchFont) ?? Font.system(size: 14))
            .foregroundColor(model.color.map { Color(uiColor: $0.uiColor) })
            .multilineTextAlignment(model.alignment?.swiftuiAlignment ?? .leading)
            .lineLimit(model.maxLines)
    }
}

/// Maps a decoded `FluxFount` to a SwiftUI `Font` (size + weight; the same
/// values `FluxFount.uiFont` would produce, expressed in SwiftUI's type).
private func switchFont(_ font: FluxFount) -> Font {
    Font.system(size: font.size, weight: font.weight.swiftuiWeight)
}

extension FluxFount.Weight {
    /// The SwiftUI equivalent weight.
    var swiftuiWeight: Font.Weight {
        switch self {
        case .ultraLight: .ultraLight
        case .thin: .thin
        case .light: .light
        case .regular: .regular
        case .medium: .medium
        case .semibold: .semibold
        case .bold: .bold
        case .heavy: .heavy
        case .black: .black
        }
    }
}

extension FluxAlignment {
    /// The SwiftUI text alignment matching the decoded horizontal bias.
    var swiftuiAlignment: TextAlignment {
        switch horizontal {
        case .start: .leading
        case .center: .center
        case .end: .trailing
        }
    }
}
