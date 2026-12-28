//  AdapterKitRuntime.swift
//  Kit → runtime value conversion for the adapter kit (FLUX-088 slice 43),
//  extracted from `AdapterKit.swift`: `toRuntime` maps a resolved kit value
//  back onto the id-based runtime vocabulary, minting string ids through the
//  shared materialization table. The runtime → kit direction lives in
//  `AdapterKit.swift`.

import Foundation
import FluxUIKit

@MainActor
func toRuntime(_ value: FluxUIKit.FluxValue, table: inout MaterializationStringTable) -> FluxValue {
    switch value {
    case let .int(i):
        return .int(i)
    case let .float(f):
        return .float(f)
    case let .bool(b):
        return .bool(b)
    case .null:
        return .null
    case let .str(s):
        return .str(table.intern(s))
    case let .handlerRef(h):
        return .handlerRef(h)
    case let .list(items):
        return .list(items.map { toRuntime($0, table: &table) })
    case let .record(props):
        var arr: [(propIndex: UInt16, value: FluxValue)] = []
        for (idx, v) in props.fields {
            arr.append((propIndex: idx, value: toRuntime(v, table: &table)))
        }
        return .record(arr)
    @unknown default:
        // A future FluxUIKit.FluxValue case (library evolution) degrades to
        // null rather than trapping — props degrade to default (AGENTS §3.5).
        return .null
    }
}

/// A type-erased box around a concrete `FluxAdapter`, hiding the
/// `associatedtype View` so heterogeneous adapters can live in one registry
/// and be driven uniformly by the reconciler.
///
/// Each box wraps a **fresh** adapter instance (the kit's adapters are
/// reference types that retain per-node state, e.g. `TextInputAdapter`'s
/// delegate), so identity and state are preserved per native view. The executor
/// is injected at creation time via the adapter's public `init(executor:)`
/// (the `executor` property is `internal` to `FluxUIKit`, so it cannot be set
/// from this module after the fact) — see `RegistryFactory` below.
