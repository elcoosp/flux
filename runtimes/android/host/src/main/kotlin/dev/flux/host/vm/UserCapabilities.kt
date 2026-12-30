package dev.flux.host.vm

/**
 * The user-capability escape hatch (FLUX-046): deterministic ids for
 * user-authored native-module wrappers.
 *
 * Framework capabilities occupy the small sequential ids `1..=15` of the
 * frozen `CAPABILITY_IDL` manifest (AGENTS.md §3.4: "ids are derived, never
 * hand-assigned" applies to *user* modules — framework ids are the vetted
 * table). A user module declared as `capability Notes { ... }` in `.flux`
 * derives BOTH of its wire ids from its names with the same FNV-1a scheme the
 * compiler uses (`flux_types::capabilities::derive_capability_id` /
 * `derive_method_id`), masked into the reserved
 * `[USER_CAP_BASE, USER_CAP_BASE + 0x1000)` band, so the server, the Kotlin
 * host, and the iOS host agree on the exact `(cap_id, method_id)` bytes that
 * travel on the wire — a user module registers itself under the derivation and
 * receives the dispatch without any hand-assigned id that could drift.
 *
 * Fixture vectors (pinned here AND in the Rust/Swift tests — if one layer
 * drifts, all three fail together):
 * - `deriveCapabilityId("Notes") == 0x1B6A`
 * - `deriveMethodId("add")    == 0x1274`
 */
public const val USER_CAP_BASE: UInt = 0x1000u

/** The exclusive upper bound of the reserved user-capability band
 * (`USER_CAP_BASE + 0x1000`; Kotlin `const val` requires a literal). */
public const val USER_CAP_END: UInt = 0x2000u

/** Whether [capId] is a user-authored escape-hatch id (never a framework id). */
public fun isUserCapabilityId(capId: UInt): Boolean = capId in USER_CAP_BASE until USER_CAP_END

/** FNV-1a (32-bit) over the UTF-8 bytes of [name] — the shared derivation hash. */
private fun fnv1a(name: String): UInt {
    var hash = 0x811c9dc5u
    for (b in name.toByteArray(Charsets.UTF_8)) {
        hash = hash xor b.toUInt()
        hash = (hash * 0x01000193u)
    }
    return hash
}

/**
 * Deterministic capability id for a user-authored native-module wrapper
 * (FLUX-046): FNV-1a(name) masked into the reserved user band, byte-for-byte
 * the same derivation the compiler's `cap_id_for` fallback performs for names
 * outside the framework manifest.
 */
public fun deriveCapabilityId(name: String): UInt = USER_CAP_BASE + (fnv1a(name) and 0x0FFFu)

/**
 * Deterministic method id for a user-authored wrapper method (FLUX-046): same
 * FNV-1a scheme and mask as [deriveCapabilityId], so user method ids never
 * collide with the framework method ids.
 */
public fun deriveMethodId(name: String): UShort = (USER_CAP_BASE + (fnv1a(name) and 0x0FFFu)).toUShort()
