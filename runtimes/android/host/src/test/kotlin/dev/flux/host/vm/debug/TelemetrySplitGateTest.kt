package dev.flux.host.vm.debug

import org.junit.jupiter.api.Test
import java.nio.file.Path
import kotlin.io.path.readText

/**
 * FLUX-088 slice gate: `runtimes/android/host/src/main/kotlin/dev/flux/host/vm/debug/Telemetry.kt`
 * is split into single-responsibility modules — the event/command model façade
 * (`Telemetry.kt`) + the wire codec (`TelemetryEncode.kt`).
 *
 * Plan row: `docs/issues/FLUX-088-split-oversized-files.md` — *"split every file
 * >300 lines into single-responsibility modules … One file per PR, each removing
 * itself from the FLUX-087's allowlist"*. `Telemetry.kt` was the wire-adjacent
 * monolith of the `:host` debug seam (event model, LE primitive writers and the
 * `Telemetry`/`DebugCommand` frame builders in one 337-line file); the cap is
 * AGENTS.md §1.2 "No files longer than 300 lines", enforced repo-wide by
 * `scripts/ci-size-gate.sh` (FLUX-087). This gate pins both the cap and the
 * allowlist re-arm, mirroring the executor gate at `dev/flux/host/FluxExecutorSplitGateTest.kt`
 * and the Rust-side gate at `crates/flux-ir/tests/lower_split_gate.rs`.
 *
 * The last test pins the public seam through the split: a real `NetworkRequest`
 * event emitted through `TelemetryBridge` still reaches the batched frame with
 * the exact header the Rust dev server decodes — the model (`Telemetry.kt`)
 * → codec (`TelemetryEncode.kt`) → batch (`TelemetryBridge`) chain the VM drove
 * before the split.
 */
class TelemetrySplitGateTest {
    /** Walks up from the Gradle working dir (the `:host` module) to the repo root. */
    private fun repoRoot(): Path {
        var dir: Path? = Path.of(System.getProperty("user.dir")).toAbsolutePath()
        while (dir != null) {
            if (dir.resolve("scripts/ci-size-gate.allowlist").toFile().exists()) return dir
            dir = dir.parent
        }
        error("repo root with scripts/ci-size-gate.allowlist not found above ${System.getProperty("user.dir")}")
    }

    private fun debugDir(): Path = repoRoot().resolve("runtimes/android/host/src/main/kotlin/dev/flux/host/vm/debug")

    /**
     * FLUX-088 / AGENTS.md §1.2: after the split both halves sit under the same
     * 300-line cap the FLUX-087 gate enforces on every other non-allowlisted file.
     */
    @Test
    fun `the telemetry model and codec are under the 300-line cap`() {
        for (name in listOf("Telemetry.kt", "TelemetryEncode.kt")) {
            val lines =
                debugDir()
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
    fun `the telemetry model is not an active allowlist escape hatch`() {
        val entry = "runtimes/android/host/src/main/kotlin/dev/flux/host/vm/debug/Telemetry.kt"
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

    /**
     * The split keeps the real wire seam intact: a `NetworkRequest` emitted into
     * the bridge is batched through the codec and the frame keeps the exact
     * header `crates/flux-ir-serde/src/telemetry.rs` decodes (MAGIC | version |
     * kind | event count, then the u32 body length and the event tag).
     */
    @Test
    fun `the bridge still batches real events through the split codec`() {
        TelemetryBridge.takePending() // drain anything a sibling test left behind
        TelemetryBridge.onBatch = null
        var frame: ByteArray? = null
        try {
            TelemetryBridge.onBatch = { frame = it }
            TelemetryBridge.emit(
                TelemetryEvent.NetworkRequest(
                    requestId = 7u,
                    method = "GET",
                    url = "http://127.0.0.1:7331/data",
                    body = null,
                    capabilityId = CAPABILITY_HTTP,
                ),
            )
            TelemetryBridge.flush()
            val bytes = checkNotNull(frame) { "flush must deliver the batched frame to onBatch" }
            // MAGIC("FLUX" little-endian) | bridge version 0x01 | kind 0x10 | count 1 (u16 LE).
            val header =
                bytes
                    .copyOfRange(0, 8)
                    .joinToString(" ") { "%02x".format(it) }
            check(header == "58 55 5c 46 01 10 01 00") {
                "unexpected frame header after the split: $header"
            }
            // u32 LE body length, then the NetworkRequest union tag 0x05.
            check(bytes[12] == 0x05.toByte()) {
                "expected the NetworkRequest tag 0x05 after the body prefix, got 0x%02x".format(bytes[12])
            }
        } finally {
            TelemetryBridge.onBatch = null
            TelemetryBridge.takePending() // leave the shared bridge empty for sibling tests
        }
    }
}
