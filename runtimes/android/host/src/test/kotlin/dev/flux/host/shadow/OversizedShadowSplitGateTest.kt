package dev.flux.host.shadow

import dev.flux.host.AdapterRegistry
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertFalse
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Test
import java.nio.file.Files
import java.nio.file.Path
import kotlin.io.path.readText

/**
 * FLUX-088 slice gate: the oversized Android host `ShadowTree.kt` is split into
 * single-responsibility modules (frame apply, patch apply, build/teardown,
 * ForEach expansion, prop materialization, routing), mirroring the Rust
 * oracle-side splits (`pipeline/`, `telemetry/`, the `vm/` family modules).
 *
 * Plan (`docs/issues/FLUX-088-split-oversized-files.md`, Solution): "Parser/
 * bytecode/telemetry/pipeline/ShadowTree/arena → natural sub-responsibilities
 * (each file's own section comments usually already hint at the split points)";
 * the cap is AGENTS.md §1.2 "No files longer than 300 lines", enforced
 * repo-wide by `scripts/ci-size-gate.sh` (FLUX-087).
 *
 * This gate pins the slice's acceptance criterion end to end:
 * 1. the split file is back under the 300-line cap;
 * 2. it is not (and does not become) an active `ci-size-gate.allowlist`
 *    escape hatch — the fix is the split, not the allowlist;
 * 3. behavior is unchanged through the real seam — the ForEach row-id
 *    derivation the executors consume (D1/D2 normative FNV-1a-32 stream with
 *    the 0x2C/0x3F marker bytes and 0x80…/0xC0… marker bits) still produces
 *    the oracle-expected ids through the public [ShadowTree] API.
 */
class OversizedShadowSplitGateTest {
    /// Walks up from the process working directory until the repo root (the
    /// directory holding `scripts/ci-size-gate.allowlist`) is found.
    private fun repoRoot(): Path {
        var dir: Path = Path.of(System.getProperty("user.dir")).toAbsolutePath()
        repeat(8) {
            if (Files.isRegularFile(dir.resolve("scripts/ci-size-gate.allowlist"))) {
                return dir
            }
            val parent =
                dir.parent
                    ?: error("repo root with scripts/ci-size-gate.allowlist not found above $dir")
            dir = parent
        }
        error("repo root with scripts/ci-size-gate.allowlist not found above $dir")
    }

    private fun shadowSource(name: String): String {
        val path =
            repoRoot().resolve("runtimes/android/host/src/main/kotlin/dev/flux/host/shadow/$name")
        assertTrue(
            Files.isRegularFile(path),
            "$name must exist under runtimes/android/host/src/main/kotlin/dev/flux/host/shadow/",
        )
        return path.readText()
    }

    private val splitFile: Pair<String, String> =
        "ShadowTree.kt" to
            "ShadowTree.kt + ShadowTree{ApplyFrame,ApplyPatch,Build,ForEach," +
            "ForEachIds,Materialize,Router,Adapter}.kt"

    @Test
    fun `split shadow file is under the 300 line cap`() {
        val (file, modules) = splitFile
        val lines = shadowSource(file).lines().count()
        assertTrue(
            lines <= 300,
            "FLUX-088 gate: shadow/$file still has $lines lines (cap 300) — " +
                "split it into single-responsibility modules: $modules",
        )
    }

    @Test
    fun `split shadow file is not allowlisted`() {
        val allowlist = repoRoot().resolve("scripts/ci-size-gate.allowlist").readText()
        val active =
            allowlist
                .lines()
                .map { it.trim() }
                .filter { it.isNotEmpty() && !it.startsWith("#") }
                .toSet()
        val entry = "runtimes/android/host/src/main/kotlin/dev/flux/host/shadow/${splitFile.first}"
        assertFalse(
            entry in active,
            "FLUX-088 gate: $entry is exempt in scripts/ci-size-gate.allowlist — " +
                "fix the file (split it) instead of allowlisting it",
        )
    }

    /**
     * The split keeps the public derivation seam intact: D1 pins
     * `fnv1a(foreachId LE ‖ 0x2C ‖ seed LE) | 0x8000_0000` for row ids and
     * `fnv1a(row_id LE ‖ 0x3F ‖ orig_id LE) | 0xC000_0000` for child ids.
     * The expected values are computed here with an independent FNV-1a-32
     * implementation, not by calling the production helper, so the gate fails
     * if the split ever changes the derivation algorithm.
     */
    @Test
    fun `split shadow tree keeps the normative foreach id derivation`() {
        val tree = ShadowTree(AdapterRegistry.fromStringTable(emptyList()))

        fun fnv(bytes: ByteArray): UInt {
            var h = 0x811c9dc5u
            for (b in bytes) {
                h = h xor (b.toUInt() and 0xFFu)
                h = h * 0x01000193u
            }
            return h
        }

        val foreachId = 0x01020304u
        val seed = 0x0102030405060708uL
        val rowBytes =
            ByteArray(4 + 1 + 8).apply {
                var v = foreachId
                for (i in 0..3) {
                    this[i] = (v and 0xFFu).toByte()
                    v = v shr 8
                }
                this[4] = 0x2C
                var sv = seed
                for (i in 5..12) {
                    this[i] = (sv and 0xFFu).toByte()
                    sv = sv shr 8
                }
            }
        val expectedRow = fnv(rowBytes) or 0x80000000u
        assertEquals(expectedRow, tree.deriveForEachRowId(foreachId, seed), "D1 row-id derivation")

        val origId = 0x000000ABu
        val childBytes =
            ByteArray(8 + 1 + 8).apply {
                var rv = expectedRow.toULong()
                for (i in 0..7) {
                    this[i] = (rv and 0xFFu).toByte()
                    rv = rv shr 8
                }
                this[8] = 0x3F
                var ov = origId.toULong()
                for (i in 9..16) {
                    this[i] = (ov and 0xFFu).toByte()
                    ov = ov shr 8
                }
            }
        val expectedChild = fnv(childBytes) or 0xC0000000u
        assertEquals(expectedChild, tree.deriveForEachChildId(expectedRow, origId), "D2 child-id derivation")

        // Marker bits: rows live in the 0x80… space, children in the 0xC0… space.
        assertTrue(expectedRow >= 0x80000000u, "row ids carry the 0x80 marker (D1)")
        assertTrue(expectedChild >= 0xC0000000u, "child ids carry the 0xC0 marker (D2)")
        assertFalse(
            tree.isStaleForEachRow(expectedRow),
            "a row never registered as destroyed is not stale",
        )
    }
}
