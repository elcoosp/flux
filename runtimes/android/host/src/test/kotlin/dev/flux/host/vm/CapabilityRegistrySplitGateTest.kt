package dev.flux.host.vm

import dev.flux.host.signal.CellState
import dev.flux.host.vm.FluxValue.RecordVal
import dev.flux.host.vm.FluxValue.StrVal
import org.junit.jupiter.api.Test
import java.nio.file.Path
import kotlin.io.path.readText

/**
 * FLUX-088 slice gate: `runtimes/android/host/src/main/kotlin/dev/flux/host/vm/CapabilityRegistry.kt`
 * is split into single-responsibility modules — the registry core (types, lookup,
 * factory entry points; `CapabilityRegistry.kt`) + the MLP dev capability table
 * (`CapabilityRegistryDev.kt`).
 *
 * Plan row: `docs/issues/FLUX-088-split-oversized-files.md` — *"split every file
 * >300 lines into single-responsibility modules … One file per PR, each removing
 * itself from the FLUX-087's allowlist"*. `CapabilityRegistry.kt` was the last
 * over-cap file in the `:host` VM module: the `(capId, methodId) → impl` registry
 * core and the ~20-entry dev table body shared one 327-line file; the cap is
 * AGENTS.md §1.2 "No files longer than 300 lines", enforced repo-wide by
 * `scripts/ci-size-gate.sh` (FLUX-087). This gate pins both the cap and the
 * allowlist re-arm, mirroring `dev/flux/host/vm/debug/TelemetrySplitGateTest.kt`
 * (slice 32) and `crates/flux-ir/tests/lower_split_gate.rs`.
 *
 * The last tests pin the public seam through the split: the built dev table still
 * answers every MLP `(capId, methodId)` key the VM can dispatch — synchronous
 * echoes (Camera/Storage/RouterNav), the async reference capability's Pending
 * cell, and the injected `NativeCapabilityHost` delegation for caps 6..=11.
 */
class CapabilityRegistrySplitGateTest {
    /** Walks up from the Gradle working dir (the `:host` module) to the repo root. */
    private fun repoRoot(): Path {
        var dir: Path? = Path.of(System.getProperty("user.dir")).toAbsolutePath()
        while (dir != null) {
            if (dir.resolve("scripts/ci-size-gate.allowlist").toFile().exists()) return dir
            dir = dir.parent
        }
        error("repo root with scripts/ci-size-gate.allowlist not found above ${System.getProperty("user.dir")}")
    }

    private fun vmDir(): Path = repoRoot().resolve("runtimes/android/host/src/main/kotlin/dev/flux/host/vm")

    /**
     * FLUX-088 / AGENTS.md §1.2: after the split both halves sit under the same
     * 300-line cap the FLUX-087 gate enforces on every other non-allowlisted file.
     */
    @Test
    fun `the registry core and dev table are under the 300-line cap`() {
        for (name in listOf("CapabilityRegistry.kt", "CapabilityRegistryDev.kt")) {
            val lines =
                vmDir()
                    .resolve(name)
                    .readText()
                    .lines()
                    .count()
            check(lines <= 300) {
                "FLUX-088 gate: $name still has $lines lines (cap 300) — " +
                    "split it into single-responsibility modules instead of allowlisting it"
            }
        }
    }

    /**
     * FLUX-088 slice contract: the split file must not remain (or return) as an
     * active allowlist escape hatch — the fix is the split, not the exemption.
     */
    @Test
    fun `the capability registry is not an active allowlist escape hatch`() {
        val entry = "runtimes/android/host/src/main/kotlin/dev/flux/host/vm/CapabilityRegistry.kt"
        val allowlist = repoRoot().resolve("scripts/ci-size-gate.allowlist").readText()
        val active =
            allowlist
                .lines()
                .map { it.trim() }
                .filter { it.isNotEmpty() && !it.startsWith("#") }
        check(!active.contains(entry)) {
            "FLUX-088 gate: $entry is exempt in scripts/ci-size-gate.allowlist — " +
                "fix the file (split it) instead of allowlisting it"
        }
    }

    /** The registry core keeps its lookup contract: a registered key resolves, an unknown one does not. */
    @Test
    fun `the registry core keeps its lookup contract`() {
        val registry =
            CapabilityRegistry.fromEntries(
                listOf(CapabilityKey(2u, 1u.toUShort()) to CapabilityImpl { _, _ -> 95u }),
            )
        checkNotNull(registry.lookup(2u, 1u.toUShort())) { "a registered key must resolve" }
        check(registry.lookup(9u, 9u.toUShort()) == null) { "an unregistered key must miss" }
    }

    /**
     * The dev table (extracted to `CapabilityRegistryDev.kt`) keeps its behavior:
     * `Storage.set`→`get` round-trips through the backend, the async reference
     * capability allocates a fresh Pending cell, and caps 6..=11 delegate to the
     * injected [NativeCapabilityHost].
     */
    @Test
    fun `the dev table still answers storage, async and native-host keys`() {
        val store = InMemoryStorageBackend()
        val registry = CapabilityRegistry.makeDev(backend = store)
        val signals = InMemorySignals()

        val setImpl =
            registry.lookup(2u, 1u.toUShort())
                ?: error("Storage.setItem (2,1) must be registered")
        val keyCell =
            setImpl.call(
                RecordVal(
                    listOf(
                        FluxValue.Field(0u.toUShort(), StrVal(7u)),
                        FluxValue.Field(1u.toUShort(), FluxValue.IntVal(41L)),
                    ),
                ),
                signals,
            )
        check(signals.read(keyCell) == FluxValue.IntVal(41L)) {
            "Storage.setItem must expose the persisted value through its cell"
        }

        val getImpl =
            registry.lookup(2u, 2u.toUShort())
                ?: error("Storage.getItem (2,2) must be registered")
        val getCell =
            getImpl.call(RecordVal(listOf(FluxValue.Field(0u.toUShort(), StrVal(7u)))), signals)
        check(signals.read(getCell) == FluxValue.IntVal(41L)) {
            "Storage.getItem must read back the persisted value"
        }

        val asyncImpl =
            registry.lookup(2u, 99u.toUShort())
                ?: error("the async reference capability (2,99) must be registered")
        val cell = asyncImpl.call(FluxValue.NullVal, signals)
        check(signals.cellState(cell) == CellState.Pending) {
            "the async reference capability must allocate a Pending cell"
        }

        val nativeImpl =
            registry.lookup(6u, 1u.toUShort())
                ?: error("Camera/native caps 6..=11 must delegate to the NativeCapabilityHost")
        check(nativeImpl.call(FluxValue.NullVal, signals) != 0u) {
            "the native-host delegation must return a result-cell id"
        }
    }
}
