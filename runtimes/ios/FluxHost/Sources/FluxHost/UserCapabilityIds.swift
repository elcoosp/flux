//  UserCapabilityIds.swift
//  FLUX-046 — the user-capability escape hatch: deterministic ids for
//  user-authored native-module wrappers.
//
//  Framework capabilities occupy the small sequential ids `1...15` of the
//  frozen `CAPABILITY_IDL` manifest. A user module declared as
//  `capability Notes { ... }` in `.flux` derives BOTH of its wire ids from
//  its names with the same FNV-1a scheme the compiler uses
//  (`flux_types::capabilities::derive_capability_id` / `derive_method_id`),
//  masked into the reserved `[USER_CAP_BASE, USER_CAP_END)` band, so the
//  server, the Kotlin host (`UserCapabilities.kt`), and this Swift host agree
//  on the exact `(cap_id, method_id)` bytes that travel on the wire
//  (AGENTS.md §3.4).

/// The reserved user-capability band base (FLUX-046). Framework ids never land here.
public let USER_CAP_BASE: UInt32 = 0x1000

/// The exclusive upper bound of the reserved user-capability band.
public let USER_CAP_END: UInt32 = 0x2000

/// Whether `capID` is a user-authored escape-hatch id (never a framework id).
public func isUserCapabilityId(_ capID: UInt32) -> Bool {
    capID >= USER_CAP_BASE && capID < USER_CAP_END
}

/// FNV-1a (32-bit) over the UTF-8 bytes of `name` — the shared derivation hash.
private func fnv1a(_ name: String) -> UInt32 {
    var hash: UInt32 = 0x811c_9dc5
    for byte in name.utf8 {
        hash = (hash ^ UInt32(byte)) &* 0x0100_0193
    }
    return hash
}

/// Deterministic capability id for a user-authored native-module wrapper
/// (FLUX-046): FNV-1a(name) masked into the reserved user band, byte-for-byte
/// the same derivation the compiler's `cap_id_for` fallback performs for names
/// outside the framework manifest.
public func deriveCapabilityId(_ name: String) -> UInt32 {
    USER_CAP_BASE + (fnv1a(name) & 0x0FFF)
}

/// Deterministic method id for a user-authored wrapper method (FLUX-046):
/// same FNV-1a scheme and mask as `deriveCapabilityId`, so user method ids
/// never collide with the framework method ids.
public func deriveMethodId(_ name: String) -> UInt16 {
    UInt16(truncatingIfNeeded: USER_CAP_BASE + (fnv1a(name) & 0x0FFF))
}
