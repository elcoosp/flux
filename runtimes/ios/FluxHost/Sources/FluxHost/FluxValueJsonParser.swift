//  FluxValueJsonParser.swift
//  JSON → `FluxValue` parser (FLUX-047 `Http.getJson` / `postJson` response
//  parsing), built on Foundation's `JSONSerialization` (the same stdlib the
//  host already uses in `VMValueJSON.swift` — no hand-rolled lexer, no new dep).
//
//  Mapping:
//  - JSON object  → `.record` whose field indices are the canonical
//    `prop_index_for_name(key)` of each member KEY (Appendix C / AGENTS.md
//    §3.2) — the same index a compiled `GET_FIELD` reads by, so a `.flux`
//    handler reads `resp.fieldName` off an `Http.getJson` response. Fields are
//    sorted ascending by index so the layout is deterministic: Foundation's
//    dictionary order is not, and the Kotlin twin (`FluxValueJson.kt`) emits
//    the same canonical indices and order.
//  - JSON array   → `.list`.
//  - string       → `.str` carrying the *interned* id. A local FNV-1a interner
//    is used here so the dev/test path produces a stable `UInt32` id; in the
//    running host the executor's resolver interns against the live wire table.
//  - number       → `.int` when integral, otherwise `.float`.
//  - boolean      → `.bool`.
//  - null         → `.null`.
//  A parse failure yields `.null` (a network fault must never crash the host).

import Foundation

enum FluxValueJsonParser {
    /// Parses `text` as JSON, returning a `FluxValue`; `.null` on any error.
    static func parse(_ text: String) -> FluxValue {
        guard let data = text.data(using: .utf8) else { return .null }
        do {
            let obj = try JSONSerialization.jsonObject(with: data, options: [])
            return box(obj)
        } catch {
            return .null
        }
    }

    /// Local FNV-1a-32 interner (dev/test path without a live resolver).
    private static func intern(_ text: String) -> UInt32 {
        var hash: UInt32 = 0x811c_9dc5
        for b in text.utf8 {
            hash ^= UInt32(b)
            hash &*= 0x0100_0193
        }
        return hash & 0x0FFF_FFFF
    }

    /// Canonical `prop_index_for_name` (Appendix C): FNV-1a-32 of the member
    /// key masked to the u16 prop-index space — the same derivation as
    /// `flux_ir::lower::prop_index_for_name` and the Kotlin
    /// `PropsIndex.propIndexForName`. GET_FIELD compiles exactly this index,
    /// so records keyed by anything else are unreadable by handlers.
    private static func propIndex(for name: String) -> UInt16 {
        var hash: UInt32 = 0x811c_9dc5
        for b in name.utf8 {
            hash ^= UInt32(b)
            hash &*= 0x0100_0193
        }
        return UInt16(truncatingIfNeeded: hash)
    }

    private static func box(_ obj: Any) -> FluxValue {
        switch obj {
        case is NSNull:
            return .null
        case let dict as [String: Any]:
            var fields: [(UInt16, FluxValue)] = []
            fields.reserveCapacity(dict.count)
            // Audit P2.27: the member KEY supplies the canonical record index
            // (`prop_index_for_name`, Appendix C) and the member VALUE the
            // field value. A positional index both collided with nothing the
            // handler reads by AND was nondeterministic (Foundation dictionary
            // order), so `resp.a` could bind to any member across runs.
            for (key, value) in dict {
                fields.append((propIndex(for: key), box(value)))
            }
            fields.sort { $0.0 < $1.0 }
            return .record(fields)
        case let arr as [Any]:
            return .list(arr.map { box($0) })
        case let s as String:
            return .str(intern(s))
        case let n as NSNumber:
            // `NSNumber` collapses bool/int/double; disambiguate via its objC type.
            if CFGetTypeID(n) == CFBooleanGetTypeID() {
                return .bool(n.boolValue)
            }
            let d = n.doubleValue
            if d == Double(n.int64Value) {
                return .int(n.int64Value)
            }
            return .float(d)
        default:
            return .null
        }
    }
}
