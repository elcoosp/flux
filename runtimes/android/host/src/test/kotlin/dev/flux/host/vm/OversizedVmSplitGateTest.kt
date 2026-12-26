package dev.flux.host.vm

import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertFalse
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Test
import java.nio.file.Files
import java.nio.file.Path
import kotlin.io.path.readText

/**
 * FLUX-088 slice gate: the two oversized Android host VM files are split into
 * single-responsibility modules, mirroring the Rust oracle's `vm/` family split
 * (`crates/flux-vm-ref/src/vm.rs`: ops_arith / ops_compare / ops_string /
 * ops_memory / ops_control + the shared interp tail).
 *
 * Plan (`docs/issues/FLUX-088-split-oversized-files.md`, Solution): "Start with
 * the two VMs and the wire codec (highest bug density)" and "Split each file
 * into single-responsibility modules (no `mod.rs` — AGENTS.md §2.1)"; the cap
 * is AGENTS.md §1.2 "No files longer than 300 lines", enforced repo-wide by
 * `scripts/ci-size-gate.sh` (FLUX-087). The allowlist header pins the flip
 * side: "Do NOT add new paths here to silence the gate — fix the file instead."
 *
 * This gate pins the slice's acceptance criterion end to end:
 * 1. each split file is back under the 300-line cap;
 * 2. neither is (or becomes) an active `ci-size-gate.allowlist` escape
 *    hatch — the fix is the split, not the allowlist;
 * 3. behavior is unchanged through the real seam — a real multi-family
 *    program (loads, arithmetic, boolean compare, string ops, list memory,
 *    jump control flow) still runs to `Halt` with the oracle-expected
 *    register/signal outcomes through [FluxBytecodeVM].
 */
class OversizedVmSplitGateTest {
    /// [Opcode.byte] is an `Int`; interpreter byte programs are `Byte`s.
    private fun OP(op: Opcode): Byte = op.byte.toByte()

    /// Walks up from the process working directory until the repo root (the
    /// directory holding `scripts/ci-size-gate.allowlist`) is found.
    private fun repoRoot(): Path {
        var dir: Path = Path.of(System.getProperty("user.dir")).toAbsolutePath()
        repeat(8) {
            if (Files.isRegularFile(dir.resolve("scripts/ci-size-gate.allowlist"))) {
                return dir
            }
            val parent = dir.parent ?: error("repo root with scripts/ci-size-gate.allowlist not found above $dir")
            dir = parent
        }
        error("repo root with scripts/ci-size-gate.allowlist not found above $dir")
    }

    private fun hostVmSource(name: String): String {
        val root = repoRoot()
        val path =
            root.resolve("runtimes/android/host/src/main/kotlin/dev/flux/host/vm/$name")
        assertTrue(
            Files.isRegularFile(path),
            "$name must exist under runtimes/android/host/src/main/kotlin/dev/flux/host/vm/",
        )
        return path.readText()
    }

    /**
     * The FLUX-088 files this slice split; every one must sit under the same
     * 300-line cap the FLUX-087 gate enforces on every other non-allowlisted file.
     */
    private val splitFiles: List<Pair<String, String>> =
        listOf(
            "FluxBytecodeVM.kt" to "FluxBytecodeVM.kt + Interp.kt (entry points + shared tail)",
            "StepResult.kt" to "StepResult.kt + StepDispatch.kt + Ops{Arith,Compare,Control,String,Memory,Capability}.kt",
        )

    @Test
    fun `split vm files are under the 300 line cap`() {
        for ((file, modules) in splitFiles) {
            val lines = hostVmSource(file).lines().count()
            assertTrue(
                lines <= 300,
                "FLUX-088 gate: vm/$file still has $lines lines (cap 300) — " +
                    "split it into single-responsibility modules: $modules",
            )
        }
    }

    @Test
    fun `split vm files are not allowlisted`() {
        val allowlist = repoRoot().resolve("scripts/ci-size-gate.allowlist").readText()
        val active =
            allowlist
                .lines()
                .map { it.trim() }
                .filter { it.isNotEmpty() && !it.startsWith("#") }
                .toSet()
        for ((file, _) in splitFiles) {
            val entry = "runtimes/android/host/src/main/kotlin/dev/flux/host/vm/$file"
            assertFalse(
                entry in active,
                "FLUX-088 gate: $entry is exempt in scripts/ci-size-gate.allowlist — " +
                    "fix the file (split it) instead of allowlisting it",
            )
        }
    }

    /**
     * The split keeps the real interpreter seam intact end to end: one program
     * touching every extracted opcode family — LOAD_* (control), ADD_I64 (arith),
     * BOOL_EQ (compare), STR_CONCAT (string), ALLOC_LIST/LIST_PUSH/LIST_LEN
     * (memory), WRITE_SIGNAL/READ_SIGNAL (signal), COND_JUMP (control) — still
     * runs to `Halt` with the oracle-expected outcomes through [FluxBytecodeVM].
     */
    @Test
    fun `split vm still runs a multi family program end to end`() {
        // r1 = 40; r2 = 2; r3 = 42; r4 = (40 == 2) → false; STR_INTERN ×2 +
        // STR_CONCAT → synthetic id; list alloc + push + len → 1;
        // MOV r0 <- r3; WRITE_SIGNAL 7 <- r0; READ_SIGNAL r0 <- 7 (echo);
        // COND_JUMP_NOT skips a poison LOAD_INT_CONST (r4 is false); HALT.
        fun row(opcode: Opcode, vararg operands: Int): ByteArray =
            byteArrayOf(opcode.byte.toByte()) + operands.map { it.toByte() }.toByteArray()

        // LOAD_INT_CONST dst(1) + i64 little-endian (8 bytes).
        fun constRow(dst: Int, value: Long): ByteArray =
            byteArrayOf(Opcode.LOAD_INT_CONST.byte.toByte(), dst.toByte()) +
                ByteArray(8) { shift -> ((value shr (8 * shift)) and 0xFF).toByte() }

        val prog: ByteArray =
            constRow(1, 40) + // r1 = 40
                constRow(2, 2) + // r2 = 2
                row(Opcode.ADD_I64, 3, 1, 2) + // r3 = 42
                row(Opcode.EQ_I64, 4, 1, 2) + // r4 = false
                row(Opcode.STR_INTERN, 5, 0x11, 0, 0, 0) + // r5 = str 0x11
                row(Opcode.STR_INTERN, 6, 0x22, 0, 0, 0) + // r6 = str 0x22
                row(Opcode.STR_CONCAT, 7, 5, 6) + // r7 = synthetic id
                row(Opcode.ALLOC_LIST, 8, 4, 0) + // r8 = []
                row(Opcode.LIST_PUSH, 8, 2) + // r8 += r2
                row(Opcode.LIST_LEN, 9, 8) + // r9 = 1
                row(Opcode.MOV, 0, 3) + // r0 = 42
                row(Opcode.WRITE_SIGNAL, 7, 0, 0, 0, 0) + // signal 7 <- r0 (42)
                row(Opcode.READ_SIGNAL, 0, 7, 0, 0, 0) + // r0 <- signal 7
                row(Opcode.COND_JUMP_NOT, 4, 10, 0, 0, 0) + // !r4 → skip poison (+10 bytes)
                constRow(0, -1L) + // poison (skipped)
                row(Opcode.HALT)
        val signals = InMemorySignals()
        val out = FluxBytecodeVM.run(prog, signals, FluxValue.NullVal)

        assertTrue(out is VmResult.Success, "multi-family program must run to Halt, got $out")
        out as VmResult.Success
        assertEquals(FluxValue.IntVal(42), out.outcome.registers[0], "READ_SIGNAL echoes the written 42 into r0")
        assertEquals(FluxValue.IntVal(42), signals.read(7u), "WRITE_SIGNAL deposited r0 into signal 7")
        assertEquals(FluxValue.BoolVal(false), out.outcome.registers[4], "BOOL_EQ compares distinct ints")
        assertEquals(FluxValue.IntVal(1), out.outcome.registers[9], "LIST_LEN observes one pushed element")
        val concat = out.outcome.registers[7]
        assertTrue(
            concat is FluxValue.StrVal &&
                concat.id != 0x11u &&
                concat.id != 0x22u,
            "STR_CONCAT assigns a synthetic id distinct from its inputs, got $concat",
        )
    }
}
