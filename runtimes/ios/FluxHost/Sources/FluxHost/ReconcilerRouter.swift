//  ReconcilerRouter.swift
//  Router child resolution of the keyed reconciler: resolves which single
//  `Screen` child of a `Router` node is active, by matching the route prop
//  against the navigation target written to signal 97 (ADR-0045).
//
//  Split out of the former monolithic `ShadowTreeReconciler.swift` (FLUX-088
//  slice 13); the bodies are verbatim.

import Foundation
import UIKit
import FluxUIKit

extension ShadowTreeReconciler {
    /// FNV-1a (32-bit) hash of [name], truncated to `UInt16` — matches the wire
    /// encoder's `prop_index_for_name` (Appendix C), so a `route` prop decoded
    /// from the server resolves to the same index here.
    static let routePropIndex: UInt16 = {
        var h: UInt32 = 0x811c_9dc5
        for b in "route".utf8 {
            h = (h ^ UInt32(b)) &* 0x0100_0193
        }
        return UInt16(truncatingIfNeeded: h)
    }()

    /// The signal id `RouterNav.navigate` writes its target to (ADR-0045).
    static let navigationRouteSignalId: UInt32 = 97

    /// For a `Router` node, returns the id of the single `Screen` child whose
    /// `route` prop equals the active navigation target (read from signal 97).
    /// When the signal is unset, malformed, or no screen matches, returns the
    /// first child so the stack always shows a screen (mirrors Android).
    func routerActiveChildId(_ node: ShadowNode, nodes: [UInt32: ShadowNode]) -> UInt32? {
        // The server lowers a router as a *component* (`componentId="Router"`),
        // so its wire `NodeKind` is `.component`, not `.router`. Accept either,
        // matching Android's `adapter?.kind == ROUTER_KIND` detection.
        let isRouter = node.kind == .router || componentNames[node.componentId] == "Router"
        guard isRouter else { return nil }
        var activeRoute: String?
        if let runtime = executorRef as? FluxExecutor,
           let record = runtime.graph.read(Self.navigationRouteSignalId) {
            // `RouterNav.navigate(target)` writes the VM's CALL_CAP `args` register to
            // signal 97. The iOS compiler lowers `RouterNav.navigate("x")` to
            // `LOAD_STR_CONST` + `CALL_CAP`, so `args` is a RAW `.str(targetId)`
            // (not a wrapped record). Accept both a raw `.str` and a `.record`
            // whose first field is a `.str`, so navigation swaps the visible screen
            // on a real tap rather than always showing the first child.
            let routeId: UInt32?
            switch record {
            case let .str(id):
                routeId = id
            case let .record(fields):
                routeId = fields.first.flatMap { field -> UInt32? in
                    if case let .str(id) = field.value { id } else { nil }
                }
            default:
                routeId = nil
            }
            // The route string id written by `RouterNav.navigate` resolves through the
            // reconciler's frame-seeded string table (the same table the screen's
            // route prop is resolved from, below), so navigation swaps the visible
            // screen on a real tap. If it is nil the signal is unset/malformed and we
            // fall back to the first child.
            if let rid = routeId, let route = currentTable().lookup(rid) {
                activeRoute = route
            }
        }
        #if DEBUG
        NSLog("[FluxRT] routerActiveChildId: kind=\(node.kind) comp=\(node.componentId) isRouter=\(isRouter) active=\(activeRoute ?? "nil")")
        #endif
        var firstChildId: UInt32?
        var matchedChild: UInt32?
        for child in node.children {
            let childIds: [UInt32]
            switch child {
            case let .node(id): childIds = [id]
            case let .splice(_, items): childIds = items.map { $0.node }
            }
            for cid in childIds {
                if firstChildId == nil { firstChildId = cid }
                guard let childNode = nodes[cid] else { continue }
                // A `Screen` is lowered by the server as a *component*
                // (`componentId="Screen"`), so its wire `NodeKind` is `.component`,
                // not `.screen`. Detect it by the resolved adapter name, matching
                // how Android finds screens (and how the router is detected above),
                // otherwise every screen child is skipped and navigation silently
                // falls back to the first child (no swap on tap).
                let isScreen = childNode.kind == .screen || componentNames[childNode.componentId] == "Screen"
                guard isScreen else { continue }
                guard let prop = childNode.props.first(where: { $0.index == Self.routePropIndex }),
                      case let .str(id) = prop.value,
                      let route = currentTable().lookup(id) else { continue }
                // When signal 97 is unset (initial render) fall back to the first
                // screen; when set, prefer the route match. Either way pick a
                // screen so the router never blanks (mirrors Android).
                if activeRoute == nil {
                    if matchedChild == nil { matchedChild = cid }
                } else if route == activeRoute {
                    if matchedChild == nil { matchedChild = cid }
                }
            }
        }
        return matchedChild ?? firstChildId
    }
}
