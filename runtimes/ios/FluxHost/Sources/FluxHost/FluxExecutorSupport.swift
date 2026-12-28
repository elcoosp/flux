//  FluxExecutorSupport.swift
//  Test/diagnostic surface for the executor (FLUX-088 slice 41): the
//  string-table-aware value describer, the per-node view accessor, handler
//  registration (R3 decode cache) and lifecycle-hook evaluation. The executor
//  state root lives in `FluxExecutor.swift`.

import Foundation

extension FluxExecutor {
    /// Human-readable description of a `FluxValue`, resolving interned string
    /// ids through the shared string `table` so signal writes can be inspected
    /// in `NSLog` output without manual id→text lookup.
    ///
    /// - Parameter value: the runtime value to describe.
    /// - Parameter table: the shared string table used for resolution.
    /// - Returns: a debug string with resolved string text; unresolved ids are
    ///   shown as `<unresolved:id>` so they are immediately visible.
    @MainActor
    static func describe(_ value: FluxValue, table: MaterializationStringTable) -> String {
        switch value {
        case .null:
            return "null"
        case .int(let n):
            return "\(n)"
        case .float(let f):
            return "\(f)"
        case .bool(let b):
            return "\(b)"
        case .str(let id):
            let resolved = table.lookup(id)
            return "\"\(resolved ?? "<unresolved:0x\(String(id, radix: 16))>")\""
        case .handlerRef(let h):
            return "handler(\(h))"
        case .list(let items):
            let elems = items.map { describe($0, table: table) }.joined(separator: ", ")
            return "[ \(elems) ]"
        case .record(let fields):
            let flds = fields.map { "\($0.propIndex): \(describe($0.value, table: table))" }.joined(separator: ", ")
            return "{ \(flds) }"
        }
    }

    /// The built native view for a node id, for test assertions (real UIKit
    /// views, not mocks).
    func view(for nodeId: UInt32) -> AnyObject? {
        reconciler.view(for: nodeId)
    }

    /// Registers handler bytecode so native controls can fire it later. The
    /// bytecode is decoded once into `[Instruction]` and cached (R3) so dispatch
    /// never re-decodes; re-registering invalidates the prior cache entry.
    func registerHandler(_ id: UInt32, closure: ClosureRef, bytecode: [UInt8]) {
        let decoded = try? Instruction.decode(bytecode)
        handlerClosures[id] = (closure: closure, bytecode: bytecode, decoded: decoded)
    }

    /// Evaluates a lifecycle handler (e.g. `onMount`/`onCleanup`, §18.4) by its
    /// handler id, without a native event payload. Used by the reconciler when a
    /// node is created or removed. A missing or unregistered id is a no-op
    /// (lifecycle blocks are optional); a VM fault is captured into `lastError`
    /// like any other dispatch.
    ///
    /// Crucially this does **not** re-reconcile: it is invoked *from within* a
    /// `reconciler.apply` pass, so re-entering the reconciler would be a
    /// re-entrant `inout self` access (a fatal "access conflict" in Swift's
    /// exclusive-access model). It folds any signal writes back into the graph
    /// (a mount/cleanup block may seed state) and returns.
    func runLifecycle(_ handlerId: UInt32) {
        currentHandlerId = handlerId
        guard let entry = handlerClosures[handlerId] else {
            // No body registered for this lifecycle hook; nothing to run.
            return
        }
        // Reuse the cached decode (R3); fall back to a one-off decode if needed.
        let instructions = entry.decoded ?? (try? Instruction.decode(entry.bytecode)) ?? []
        let (outcome, error) = evaluate(instructions: instructions, payload: .null)
        if let error { lastError = error; return }
        guard let outcome else { return }
        // Fold written signals back into the live graph without re-reconciling.
        for (id, value) in outcome.signals { graph.write(id, value) }
    }
}
