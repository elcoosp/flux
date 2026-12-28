//  AdapterKitHash.swift
//  Prop-hash fingerprinting for the adapter kit (FLUX-088 slice 43),
//  extracted from `AdapterKit.swift`: the FNV-1a-based `propHash` used by the
//  reconciler to skip no-op prop updates. The translation layer lives in
//  `AdapterKit.swift`.

import Foundation

func propHash(_ props: [Prop]) -> UInt64 {
    var h: UInt64 = 0xcbf2_9ce4_8422_2325
    for p in props {
        h = fnv1aMix(h, UInt64(p.index))
        h = fnv1aMix(h, rawValueHash(p.value))
    }
    return h
}

/// One FNV-1a mixing step.
private func fnv1aMix(_ h: UInt64, _ v: UInt64) -> UInt64 {
    (h ^ v) &* 0x0000_0100_0000_01b3
}

/// Stable raw hash of a `FluxValue` that does not consult the string table (R2).
private func rawValueHash(_ v: FluxValue) -> UInt64 {
    switch v {
    case .null:
        return 0
    case let .int(n):
        return fnv1aMix(1, UInt64(bitPattern: n))
    case let .float(d):
        return fnv1aMix(2, d.bitPattern)
    case let .bool(b):
        return fnv1aMix(3, b ? 1 : 0)
    case let .str(id):
        return fnv1aMix(4, UInt64(id))
    case let .handlerRef(id):
        return fnv1aMix(5, UInt64(id))
    case let .list(items):
        var h: UInt64 = 6
        for item in items { h = fnv1aMix(h, rawValueHash(item)) }
        return h
    case let .record(fields):
        var h: UInt64 = 7
        for field in fields {
            h = fnv1aMix(h, UInt64(field.propIndex))
            h = fnv1aMix(h, rawValueHash(field.value))
        }
        return h
    }
}

/// Converts a kit `FluxUIKit.FluxValue` (resolved strings) back to the runtime's
/// id-based `FluxValue`, interning any resolved string into the shared
/// `MaterializationStringTable`. Used to hand a native event's payload to the VM,
/// which speaks id-based values.
///
/// Native event payloads carry concrete Swift strings (e.g. text typed into a
/// `TextField`). Those are interned locally into the shared table — no round-trip
/// to the dev server — so the interned id is visible to both the VM (immediately,
/// in the same `dispatch`) and the kit on the next reconcile. The id is
/// host-local (`>= 0xC000_0000`) and never crosses the wire as a canonical id
/// (brittleness 4c).
/// - Parameter table: the live shared string table; mutations are visible to the
///   reconciler's `currentTable()` because they share the same instance.
