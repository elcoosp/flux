package dev.flux.host

import dev.flux.host.vm.USER_CAP_BASE
import dev.flux.host.vm.USER_CAP_END
import dev.flux.host.vm.deriveCapabilityId
import dev.flux.host.vm.deriveMethodId
import dev.flux.host.vm.isUserCapabilityId
import dev.flux.host.vm.requiredPermission
import dev.flux.host.vm.PermissionKind
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertFalse
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Test

/**
 * FLUX-046 — the Kotlin user-capability derivation must reproduce the
 * compiler's `derive_capability_id`/`derive_method_id` byte-for-byte
 * (AGENTS.md §3.4: the server and both hosts agree on the exact
 * `(cap_id, method_id)` bytes that travel on the wire).
 *
 * The fixture vectors below are pinned in THREE layers on purpose:
 * `crates/flux-vm-ref/tests/user_capability_dispatch.rs` (oracle),
 * `UserCapabilityIdsTests.swift` (iOS host), and this file. If any layer
 * drifts, all three fail together.
 */
class UserCapabilityIdsTest {
    @Test
    fun `derivation matches the compiler fixture vectors`() {
        assertEquals(0x1B6Au, deriveCapabilityId("Notes"), "cap id for the Notes wrapper")
        assertEquals(0x1274u.toUShort(), deriveMethodId("add"), "method id for Notes.add")
    }

    @Test
    fun `derivation is deterministic and lands in the reserved band`() {
        assertEquals(deriveCapabilityId("Notes"), deriveCapabilityId("Notes"))
        assertEquals(deriveMethodId("add"), deriveMethodId("add"))
        val derived = (1..64).map { deriveCapabilityId("module$it") }
        assertTrue(
            derived.all { it >= USER_CAP_BASE && it < USER_CAP_END },
            "every derived id must land in [0x1000, 0x2000) — got ${derived.filterNot { it >= USER_CAP_BASE && it < USER_CAP_END }}",
        )
        assertFalse(derived.contains(1u), "user ids never collide with framework id 1")
    }

    @Test
    fun `user band requires the explicit native grant`() {
        val notes = deriveCapabilityId("Notes")
        assertTrue(isUserCapabilityId(notes), "the derived id is a user-capability id")
        assertEquals(
            PermissionKind.NativeModule,
            requiredPermission(notes, deriveMethodId("add").toUInt()),
            "a user capability must gate on .native — the escape hatch never bypasses the gate",
        )
        assertEquals(
            null,
            requiredPermission(0xDEADBEEFu, 0u),
            "ids outside both bands stay ungated-by-table (the VM faults them as denied)",
        )
    }
}
