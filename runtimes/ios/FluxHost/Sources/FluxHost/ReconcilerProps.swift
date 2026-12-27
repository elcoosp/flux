//  ReconcilerProps.swift
//  Prop materialisation of the keyed reconciler (ADR-0027 T14): runs a
//  node's compiled prop thunk against the live signal graph to produce the
//  dynamic props, degrading to the shipped static props whenever the thunk
//  is absent, unseeded, or fails.
//
//  Split out of the former monolithic `ShadowTreeReconciler.swift` (FLUX-088
//  slice 13); the bodies are verbatim.

import Foundation
import UIKit
import FluxUIKit

extension ShadowTreeReconciler {
    /// Resolves the string table used to resolve prop strings. The reconciler
    /// keeps its own table, synced from every applied frame, so prop resolution
    /// never depends on reaching back into the executor.
    func currentTable()->MaterializationStringTable{
        table
    }

    /// Materialises the props of `node` by running its ADR-0027 prop thunk
    /// against the live signal graph, falling back to the shipped static props
    /// when the node has no thunk or the thunk cannot be evaluated.
    ///
    /// For a dynamic node the lowering compiled every prop expression into a
    /// single closure whose result `Record` (in `r1`) holds each prop value at
    /// its field position; `meta.layout` maps that position to the on-wire
    /// `PropIdx`. A node with no thunk (pure literals / control-only) returns its
    /// shipped props unchanged.
    func materializeProps(for nodeId: UInt32, fallbackProps: [Prop]) -> [Prop] {
        guard let meta = signalMeta[nodeId], let thunk = meta.thunk else {
            #if DEBUG
            NSLog("[materialize] node \(nodeId) no thunk (meta=\(signalMeta[nodeId] != nil)) -> shipped \(fallbackProps.count) props")
            #endif
            return fallbackProps
        }
        // Skip thunk evaluation if any dependency signal is unseeded (null).
        // This happens for template children of a ForEach: their thunks
        // reference the ForEach's itemSlot signal, which is only seeded
        // per-row during ForEach expansion (which happens after this node's
        // props are materialized). Running the thunk here would read null →
        // nullDereference crash. The per-row reconcile (with seeded itemSlot)
        // will materialize these props correctly.
        let hasUnseededDeps = meta.deps.contains { dep in
            guard let value = executorRef?.graph.read(dep) else {
                return true // unseeded signal
            }
            if case .null = value {
                return true // explicitly null
            }
            return false
        }
        if hasUnseededDeps {
            #if DEBUG
            NSLog("[materialize] node \(nodeId) thunk deps unseeded (deps=\(meta.deps)) -> shipped \(fallbackProps.count) props")
            #endif
            return fallbackProps
        }
        guard let bytecode = thunkBlobs[Data(thunk.hash)],
              let runtime = executorRef as? FluxExecutor else {
            #if DEBUG
            NSLog("[materialize] node \(nodeId) thunk present but bytecode missing (blobs=\(thunkBlobs.count), hash=\(Data(thunk.hash).map { String(format: "%02x", $0) }.joined()))")
            #endif
            return fallbackProps
        }
        do {
            // The thunk only reads signals; run it against a copy of the live
            // graph so materialisation never mutates graph state. Derived strings
            // (e.g. `STR_CONCAT` results) are interned synchronously into the
            // shared `MaterializationStringTable` (brittleness 4c) — no server
            // round-trip for local strings.
            var store = runtime.graph
            let outcome = try FluxBytecodeVM.run(
                bytecode,
                signals: &store,
                payload: .null,
                stringTable: currentTable()
            )
            #if DEBUG
            let regs = (0..<16).map { FluxExecutor.describe(outcome.registers[$0], table: currentTable()) }
                .enumerated().map { "r\($0.offset)=\($0.element)" }
            NSLog("[FluxRT] thunk HALT node %d regs: %@", nodeId, regs.joined(separator: " "))
            #endif
            guard case let .record(fields) = outcome.registers[1] else {
                #if DEBUG
                NSLog("[materialize] node \(nodeId) thunk result r1 not a record: \(outcome.registers[1])")
                #endif
                return fallbackProps
            }
            var props: [Prop] = []
            props.reserveCapacity(meta.layout.count)
            for (position, propIdx) in meta.layout.enumerated() {
                // The thunk's result `Record` is positional: field `position`
                // holds the value that must be stored under `meta.layout[position]`
                // (the canonical `PropIdx`). So read by position, not by key
                // (Appendix C / ADR-0027 prop-thunk contract). User *data* records
                // (e.g. an appended `Task`) are canonical-keyed, but they are read
                // by the thunk via `GET_FIELD` (which looks up by canonical key),
                // never positionally here.
                guard position < fields.count else { break }
                props.append(Prop(index: propIdx, value: fields[position].value))
            }
            #if DEBUG
            let resolved = props.map { p -> String in
                if case let .str(id) = p.value { return currentTable().lookup(id) ?? "UNRESOLVED(\(id))" }
                return "\(p.value)"
            }
            NSLog("[materialize] node \(nodeId) OK resolved=\(resolved)")
            #endif
            return props
        } catch {
            #if DEBUG
            NSLog("[materialize] node \(nodeId) thunk THREW: \(error)")
            #endif
            // Materialisation is best-effort: degrade to shipped props rather
            // than leaving the view stale or crashing the reconcile.
            return fallbackProps
        }
    }
}
