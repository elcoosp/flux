//  AdapterKitAdapter.swift
//  The type-erased adapter holder for the adapter kit (FLUX-088 slice 43),
//  extracted from `AdapterKit.swift`: `AnyFluxAdapter` wraps one concrete
//  `FluxUIKit.FluxAdapter` so the reconciler drives view
//  creation/update/teardown without per-component generics. The registry that
//  produces these lives in `AdapterKitRegistry.swift`.

import Foundation
import FluxUIKit

struct AnyFluxAdapter {
    /// Holds the concrete adapter so its operation closures reference a stable
    /// instance for the node's lifetime.
    private final class Holder<A: FluxAdapter> {
        let adapter: A
        init(_ adapter: A) { self.adapter = adapter }
    }

    private let holder: AnyObject
    private let createImpl: () -> AnyObject
    private let updateImpl: (AnyObject, Props, Props) -> Void
    private let setChildrenImpl: (AnyObject, [AnyObject]) -> Void
    private let bindImpl: (AnyObject, FluxHandlerId, FluxNodeId) -> Void
    private let destroyImpl: (AnyObject) -> Void

    /// Wraps a concrete adapter, capturing its `create`/`update`/`setChildren`/
    /// `bindHandler`/`destroy` entry points behind `AnyObject` views.
    init<A: FluxAdapter>(_ adapter: A) {
        let holder = Holder(adapter)
        self.holder = holder
        self.createImpl = { holder.adapter.create() }
        self.updateImpl = { view, old, new in
            guard let v = view as? A.View else { return }
            holder.adapter.update(v, from: old, to: new)
        }
        self.setChildrenImpl = { view, children in
            guard let v = view as? A.View else { return }
            holder.adapter.setChildren(children, on: v)
        }
        self.bindImpl = { view, handlerId, nodeId in
            guard let v = view as? A.View else { return }
            holder.adapter.bindHandler(handlerId, to: v, nodeId: nodeId)
        }
        self.destroyImpl = { view in
            guard let v = view as? A.View else { return }
            holder.adapter.destroy(v)
        }
    }

    /// Creates a fresh native view.
    func create() -> AnyObject { createImpl() }

    /// Applies a prop diff onto an existing view.
    func update(_ view: AnyObject, from old: Props, to new: Props) {
        updateImpl(view, old, new)
    }

    /// Reconciles `view`'s children.
    func setChildren(_ children: [AnyObject], on view: AnyObject) {
        setChildrenImpl(view, children)
    }

    /// Binds `handlerId` to `view`, scoped to `nodeId`.
    func bindHandler(_ handlerId: FluxHandlerId, to view: AnyObject, nodeId: FluxNodeId) {
        bindImpl(view, handlerId, nodeId)
    }

    /// Tears down `view`'s bindings.
    func destroy(_ view: AnyObject) {
        destroyImpl(view)
    }

    /// Stable per-box identity. Two `AnyFluxAdapter` values wrap different
    /// `Holder` instances iff the registry produced fresh adapters, so tests
    /// can assert freshness without reaching into the private storage.
    var instanceIdentity: ObjectIdentifier { ObjectIdentifier(holder) }
}

/// A closure that builds a fresh adapter pre-wired to `executor`, used by the
/// registry so each created adapter dispatches native events back to the host
/// coordinator without retaining the runtime.
typealias RegistryFactory = ((any FluxUIKit.FluxExecutor)?) -> AnyFluxAdapter

/// Resolves a `ComponentId` to a fresh adapter instance.
///
/// The wire carries component ids that are the server's interned *component
/// names* (Appendix D §D.3). A primitive such as `Text` is interned to some
/// `ComponentId` on the server; that id is content-dependent and collides with
/// the host's own hardcoded primitive ids, so we must resolve the id → *name*
/// through the Init frame's string table and look the adapter up by name. The
/// registry is therefore keyed by name, and `make` translates the incoming id
/// to a name before binding.
