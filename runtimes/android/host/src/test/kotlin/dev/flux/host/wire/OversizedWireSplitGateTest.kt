package dev.flux.host.wire

import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertFalse
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Test
import org.junit.jupiter.api.assertThrows
import java.nio.file.Files
import java.nio.file.Path
import kotlin.io.path.readBytes
import kotlin.io.path.readText

/**
 * FLUX-088 slice gate: the oversized Android host wire decoder
 * `FrameDeserializer.kt` is split into single-responsibility modules
 * (per-frame-type Init/Delta/Error + shared patch/handler/node/value leaf
 * readers), mirroring the Rust `frame/` split (FLUX-088 slice 1) and the
 * Android `vm/` + `shadow/` family splits (slices 8–9).
 *
 * Plan (`docs/issues/FLUX-088-split-oversized-files.md`, Solution): "frame.rs +
 * wire.rs → per-frame-type modules (hello/init/delta/heartbeat/dispatch/intern)
 * + a shared encode/decode core" — this slice is the Kotlin host decoder leg of
 * that same wire-codec noun; the cap is AGENTS.md §1.2 "No files longer than
 * 300 lines", enforced repo-wide by `scripts/ci-size-gate.sh` (FLUX-087).
 *
 * This gate pins the slice's acceptance criterion end to end:
 * 1. the split file is back under the 300-line cap;
 * 2. it is not (and does not become) an active `ci-size-gate.allowlist`
 *    escape hatch — the fix is the split, not the allowlist;
 * 3. behavior is unchanged through the real seam — every committed
 *    `fixtures/wire` frame (the FLUX-083 cross-decoder lockstep corpus) still
 *    decodes through the public [FrameDeserializer.deserialize] API: both
 *    protocol legs (v2 fallback + v3), the Init and Delta frame types, and the
 *    fail-closed version rejection (FLUX-050 / ADR-0056).
 */
class OversizedWireSplitGateTest {
    /// Walks up from the process working directory until the repo root (the
    /// directory holding `scripts/ci-size-gate.allowlist`).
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

    private fun wireSource(name: String): String {
        val path =
            repoRoot().resolve("runtimes/android/host/src/main/kotlin/dev/flux/host/wire/$name")
        assertTrue(
            Files.isRegularFile(path),
            "$name must exist under runtimes/android/host/src/main/kotlin/dev/flux/host/wire/",
        )
        return path.readText()
    }

    private fun fixture(name: String): ByteArray {
        val path = repoRoot().resolve("fixtures/wire/$name")
        assertTrue(Files.isRegularFile(path), "committed fixture fixtures/wire/$name must exist")
        return path.readBytes()
    }

    private val dispatchFile: String = "FrameDeserializer.kt"

    private val splitModules: List<String> =
        listOf(
            "FrameDeserializerInit.kt",
            "FrameDeserializerDelta.kt",
            "FrameDeserializerError.kt",
            "FrameDeserializerPatch.kt",
            "FrameDeserializerHandler.kt",
            "FrameDeserializerNode.kt",
            "FrameDeserializerValue.kt",
        )

    private val splitDescription: String =
        "$dispatchFile + " + splitModules.joinToString(", ")

    @Test
    fun `split wire decoder file is under the 300 line cap`() {
        val lines = wireSource(dispatchFile).lines().count()
        assertTrue(
            lines <= 300,
            "FLUX-088 gate: wire/$dispatchFile still has $lines lines (cap 300) — " +
                "split it into single-responsibility modules: $splitDescription",
        )
    }

    @Test
    fun `split wire decoder file is not allowlisted`() {
        val allowlist = repoRoot().resolve("scripts/ci-size-gate.allowlist").readText()
        val active =
            allowlist
                .lines()
                .map { it.trim() }
                .filter { it.isNotEmpty() && !it.startsWith("#") }
                .toSet()
        val entry = "runtimes/android/host/src/main/kotlin/dev/flux/host/wire/$dispatchFile"
        assertFalse(
            entry in active,
            "FLUX-088 gate: $entry is exempt in scripts/ci-size-gate.allowlist — " +
                "fix the file (split it) instead of allowlisting it",
        )
    }

    /** The shared split modules exist as siblings of the dispatcher (the slice's file map). */
    @Test
    fun `split wire decoder modules exist`() {
        for (module in splitModules) {
            assertTrue(
                Files.isRegularFile(
                    repoRoot().resolve(
                        "runtimes/android/host/src/main/kotlin/dev/flux/host/wire/$module",
                    ),
                ),
                "FLUX-088 split module $module must exist next to the dispatcher",
            )
        }
    }

    /**
     * The split keeps the public decode seam intact: the committed v3 corpus
     * (current protocol) decodes through [FrameDeserializer.deserialize] with
     * the structural content the Rust golden test pins (`fixtures_golden.rs`).
     */
    @Test
    fun `split decoder still decodes the committed v3 fixtures`() {
        val init = FrameDeserializer.deserialize(fixture("init_v3.bin"))
        assertEquals(3, init.version.toInt(), "init_v3.bin carries protocol version 3")
        assertTrue(init.fullTree, "init_v3.bin is a full-tree Init frame")
        val root = checkNotNull(init.root) { "init_v3 must decode a root node" }
        assertTrue(
            root.props.isNotEmpty() || root.children.isNotEmpty(),
            "init_v3 should have a root with props and/or children (Rust golden parity)",
        )
        assertTrue(init.strings.isNotEmpty(), "init_v3 carries a literal string table")

        val delta = FrameDeserializer.deserialize(fixture("delta_v3.bin"))
        assertEquals(3, delta.version.toInt(), "delta_v3.bin carries protocol version 3")
        assertFalse(delta.fullTree, "delta_v3.bin is a patch Delta frame")
        assertTrue(
            delta.patches.isNotEmpty(),
            "delta_v3 should contain at least one patch (Rust golden parity)",
        )
    }

    /**
     * The v2 fallback path (ADR-0059 §"Migration and compatibility") is
     * dispatched per-length-prefix by [ByteReader.count]; the split moved the
     * frame-type readers but the version gate must still accept the legacy leg.
     */
    @Test
    fun `split decoder still decodes the committed v2 fallback fixtures`() {
        val init = FrameDeserializer.deserialize(fixture("init_v2.bin"))
        assertEquals(2, init.version.toInt(), "init_v2.bin carries protocol version 2")
        assertTrue(init.fullTree, "init_v2.bin is a full-tree Init frame")
        checkNotNull(init.root) { "init_v2 must decode a root node" }

        val delta = FrameDeserializer.deserialize(fixture("delta_v2.bin"))
        assertEquals(2, delta.version.toInt(), "delta_v2.bin carries protocol version 2")
        assertFalse(delta.fullTree, "delta_v2.bin is a patch Delta frame")
        assertTrue(delta.patches.isNotEmpty(), "delta_v2 should contain at least one patch")

        // The v2/v3 pairs share identical structural content (fixtures/wire
        // README) — the string table size must agree across the protocol legs,
        // proving the count dispatch widened without changing the content.
        assertEquals(
            init.strings.size,
            FrameDeserializer.deserialize(fixture("init_v3.bin")).strings.size,
            "init v2/v3 pairs share identical structural content",
        )
    }

    /** The fail-closed version rejection (FLUX-050 / ADR-0056) survives the split. */
    @Test
    fun `split decoder still rejects the unsupported version fail closed`() {
        val bytes = fixture("unsupported-version.bin")
        assertEquals(
            4,
            bytes[4].toInt(),
            "unsupported-version.bin must carry the unsupported version byte (v4)",
        )
        assertThrows<WireError> {
            FrameDeserializer.deserialize(bytes)
        }
    }
}
