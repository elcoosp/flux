//  IconAdapter.swift
//  FluxUIKit — `Icon` → SF Symbol `UIImageView` (FLUX-093, roadmap §4
//  media & input).

import UIKit

/// Declarative adapter mapping a Flux `Icon` node to a vector-symbol
/// `UIImageView` (unified tier; AGENTS.md §3.5).
///
/// Props are read by name; the index is the FNV-1a-32 digest of the name
/// masked to `u16` (`Props.propIndex`), derived identically on server and
/// client (AGENTS.md §3.2) — never a hardcoded positional index. Fields:
/// - `name: String` (required) — platform-agnostic glyph name; the release
///   codegen resolves it through the shared glyph table, and the dev host
///   renders the SF Symbol of the same name, degrading to the default symbol
///   when unknown (Appendix F degrade-to-default, never a crash).
/// - `size: Option[Float]` — explicit point size.
/// - `color: Option[Color]` — tint.
/// - `label: Option[String]` — accessibility description (icons carry no
///   visible text, so the label is the a11y contract, FLUX-044 from day one).
///
/// Symbol resolution is synchronous (`UIImage(systemName:)`), so unlike
/// `ImageAdapter` there is no in-flight load generation to invalidate. The
/// view is configured on the main actor because UIKit views may only be
/// touched from the main thread.
@MainActor
public final class IconAdapter: FluxAdapter {
    public typealias View = UIImageView
    weak var executor: (any FluxExecutor)?

    /// The two optional Auto Layout size constraints installed for the `size`
    /// prop. Stored so update mutates `constant` on change rather than
    /// accumulating a fresh constraint per call (same contract as
    /// `ImageAdapter`).
    private var widthConstraint: NSLayoutConstraint?
    private var heightConstraint: NSLayoutConstraint?

    /// The glyph rendered when `name` is missing/unknown. A system symbol is
    /// used so it is always available and never `nil` (Appendix F
    /// degrade-to-default; mirrors the codegen glyph table's default).
    private static let defaultSymbol: UIImage = {
        UIImage(systemName: "star") ?? UIImage()
    }()

    public init(executor: (any FluxExecutor)? = nil) { self.executor = executor }

    public func create() -> UIImageView {
        let view = UIImageView()
        view.contentMode = .scaleAspectFit
        view.clipsToBounds = true
        view.image = Self.defaultSymbol
        return view
    }

    public func update(_ view: UIImageView, from old: Props, to new: Props) {
        // `size` installs two real Auto Layout constraints and mutates their
        // constants, so props are honest under Auto Layout and no constraints
        // accumulate (audit fix pattern shared with `ImageAdapter`).
        if let size = new.getFloat(named: "size") {
            if let c = widthConstraint {
                c.constant = CGFloat(size)
            } else {
                let c = view.widthAnchor.constraint(equalToConstant: CGFloat(size))
                c.isActive = true
                widthConstraint = c
            }
            if let c = heightConstraint {
                c.constant = CGFloat(size)
            } else {
                let c = view.heightAnchor.constraint(equalToConstant: CGFloat(size))
                c.isActive = true
                heightConstraint = c
            }
        }
        if let color = new.getColor(named: "color") {
            view.tintColor = UIColor(
                red: CGFloat(color.red),
                green: CGFloat(color.green),
                blue: CGFloat(color.blue),
                alpha: CGFloat(color.alpha)
            )
        }
        if let label = new.getString(named: "label") {
            view.accessibilityLabel = label
        }
        guard let name = new.getString(named: "name"), !name.isEmpty else {
            // Missing/empty `name` is a degrade, not a crash: show the default
            // symbol rather than a stale glyph (BR-003 contract).
            view.image = Self.defaultSymbol
            return
        }
        view.image = UIImage(systemName: name) ?? Self.defaultSymbol
    }

    public func setChildren(_ children: [AnyObject], on view: UIImageView) {
        // `Icon` is a leaf; the runtime never sends children.
    }

    public func bindHandler(_ handlerId: FluxHandlerId, to view: UIImageView, nodeId: FluxNodeId) {
        // `Icon` has no handlers.
    }

    public func destroy(_ view: UIImageView) {
        // Deactivate the stored size constraints so a reused view does not
        // keep stale dimensions.
        widthConstraint?.isActive = false
        heightConstraint?.isActive = false
        widthConstraint = nil
        heightConstraint = nil
        view.accessibilityLabel = nil
        view.image = Self.defaultSymbol
    }
}
