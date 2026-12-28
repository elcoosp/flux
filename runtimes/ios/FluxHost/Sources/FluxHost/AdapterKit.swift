//  AdapterKit.swift
//  Native adapter bridge (FLUX-016).
//
//  Wires the real `FluxUIKit` adapter kit into the FLUX-006 runtime. The
//  runtime speaks an id-based value vocabulary (`FluxValue` with interned
//  string ids); the kit speaks resolved values (`FluxValue` with
//  concrete `String`s). This module is the translation layer plus a
//  `ComponentId -> adapter instance` registry driven by the Init frame's
//  string table.
//
//  Split into single-responsibility modules (FLUX-088 slice 43): this file
//  carries the string-resolver vocabulary and the runtime → kit conversion
//  (`toKit`/`kitProps`); the prop hash lives in `AdapterKitHash.swift`, the
//  kit → runtime direction in `AdapterKitRuntime.swift`, the type-erased
//  adapter holder in `AdapterKitAdapter.swift` and the registry in
//  `AdapterKitRegistry.swift`.

import Foundation
import FluxUIKit

/// Read-only access to an interned string table, abstracting over the concrete
/// `MaterializationStringTable` so the VM can resolve `STR_LEN` / `STR_CONCAT`
/// without depending on the runtime's concrete type (Appendix E §E.1).
///
/// Derived strings (e.g. a `STR_CONCAT` result inside a prop thunk) are interned
/// *locally* into the same shared table instance via `intern(_:)` — the table is
/// a reference type, so the id the VM mints is the one the kit later resolves.
/// This mirrors the Android host's shared `materializationStrings` resolver and
/// avoids a round-trip to the dev server (brittleness 4c).
protocol StringResolver {
    /// Resolves an interned `StringId` to its text, or `nil` if unknown.
    func lookup(_ id: UInt32) -> String?

    /// Interns a freshly-derived `value`, returning the id it was stored under.
    /// Implementations mint a host-local id above `nextDerivedId` ceiling; the
    /// id need only be resolvable via `lookup` on the same instance.
    mutating func intern(_ value: String) -> UInt32
}

/// A reference-type string table used for prop-thunk materialisation
/// (ADR-0027 T14). A `class` (not a value type) so the VM's `run` interns
/// derived strings (e.g. `STR_CONCAT` results) into the *same* instance the
/// reconciler resolves later — so a thunk that builds a derived label produces a
/// string id the kit can actually look up. This mirrors the Android host's
/// shared `materializationStrings` resolver.
///
/// The same instance is shared between the executor and the reconciler
/// (constructed once in `FluxExecutor.init` and passed to `ShadowTreeReconciler`),
/// so strings interned during VM evaluation (thunk materialisation, native event
/// payloads) are visible to kit prop resolution. Server seeds come from the Init
/// frame's string entries (via `seed` / `store`); host-derived strings get ids
/// from `intern` in the high local range `>= 0xC000_0000` and never cross the
/// wire as canonical ids (brittleness 4c).
public final class MaterializationStringTable: StringResolver, @unchecked Sendable {
    /// The ceiling above which host-local derived ids start and below which the
    /// next counter wraps (see `intern`). Guarded so a long session cannot
    /// silently bleed into the server-assigned range or overflow to zero.
    private static let derivedIdCeiling: UInt32 = 0xFFFF_FFFF
    private var strings: [UInt32: String] = [:]
    private var reverseLookup: [String: UInt32] = [:]
    /// Host-local derived string id counter (above the server seed range).
    private var nextDerivedId: UInt32 = 0xC000_0000

    public init() {}

    /// Seeds the table from a frame's string entries (literals + component names).
    /// Server-assigned ids land here untouched; they are the canonical ids the
    /// kit resolves during materialisation.
    public func seed(_ entries: [StringEntry]) {
        for entry in entries {
            strings[entry.stringId] = entry.value
            reverseLookup[entry.value] = entry.stringId
        }
    }

    public func lookup(_ id: UInt32) -> String? { strings[id] }

    /// Resolves a string to its interned id, or `nil` if unknown.
    public func id(for value: String) -> UInt32? { reverseLookup[value] }

    /// Every known string id (used to discover declared components).
    public var ids: [UInt32] { Array(strings.keys) }

    /// Stores a server-assigned canonical string id, so the reconciler can
    /// resolve it during prop materialisation. Called from the Init frame's
    /// string entries and from native-event payload interning.
    public func store(id: UInt32, value: String) {
        strings[id] = value
        reverseLookup[value] = id
    }

    /// Mints a host-local id for a freshly-derived string (e.g. a `STR_CONCAT`
    /// result or a `TextField` payload), so the kit resolves the same id later.
    /// The id is `>= 0xC000_0000` and never crosses the wire as a canonical id
    /// (brittleness 4c — host-only). If the counter would wrap past its ceiling,
    /// we trap rather than silently colliding with server-assigned ranges.
    public func intern(_ value: String) -> UInt32 {
        if let existing = reverseLookup[value] { return existing }
        let id = nextDerivedId
        // Guard against wrap into the server-assigned range (FLUX-084). After
        // ~1 billion host-derived uniques in a single session we fail loud
        // rather than risk a non-canonical id leaking across the wire.
        if id == MaterializationStringTable.derivedIdCeiling {
            fatalError("MaterializationStringTable.intern: derived id counter exhausted")
        }
        nextDerivedId = nextDerivedId &+ 1
        strings[id] = value
        reverseLookup[value] = id
        return id
    }
}

/// A `StringResolver` that holds nothing: lookups miss. Used by offline VM
/// evaluation (the ISA conformance vectors), where `STR_LEN` / `STR_CONCAT` are
/// not exercised, so resolution is a no-op.
struct EmptyStringTable: StringResolver {
    func lookup(_ id: UInt32) -> String? { nil }
    mutating func intern(_ value: String) -> UInt32 { 0 }
}

/// Translates a runtime `FluxValue` (id-based, interned strings) into the
/// kit's resolved `FluxUIKit.FluxValue` using `table` for string ids.
///
/// - Parameter table: the live string table used to resolve `.str` ids.
/// - Returns: the equivalent kit value; unresolved string ids fall back to a
///   debug representation so an adapter never receives a dangling reference.
@MainActor
func toKit(_ value: FluxValue, table: any StringResolver) -> FluxUIKit.FluxValue {
    switch value {
    case let .int(i):
        return .int(i)
    case let .float(f):
        return .float(f)
    case let .bool(b):
        return .bool(b)
    case .null:
        return .null
    case let .str(id):
        let resolved = table.lookup(id)
        if resolved == nil {
            NSLog("[FluxRT] UNRESOLVED str id=0x\(String(id, radix: 16)) — string-store seam!")
        }
        return .str(resolved ?? "⟨unresolved:0x\(String(id, radix: 16))⟩")
    case let .handlerRef(h):
        return .handlerRef(h)
    case let .list(items):
        return .list(items.map { toKit($0, table: table) })
    case let .record(fields):
        var dict: [UInt16: FluxUIKit.FluxValue] = [:]
        for field in fields {
            dict[field.propIndex] = toKit(field.value, table: table)
        }
        return .record(Props(dict))
    }
}

/// Builds a kit `Props` map from runtime `Prop`s, resolving strings via `table`.
@MainActor
func kitProps(_ props: [Prop], table: any StringResolver) -> Props {
    var fields: [UInt16: FluxUIKit.FluxValue] = [:]
    for p in props {
        fields[p.index] = toKit(p.value, table: table)
    }
    return Props(fields)
}

/// Content hash of raw runtime props (Perf R2), computed WITHOUT resolving
/// interned strings through the string table. It folds each prop's index and the
/// raw `FluxValue` payload, so two prop sets that differ only in string *resolution*
/// but share the same `FluxValue` ids hash identically — which is the correct
/// comparison domain for "did this node's props change": the adapter ultimately
/// renders the `FluxValue`, not the resolved Swift string. Hashing the raw values
/// also avoids the per-prop string-table walk that `kitProps(_:).hash` would do.
