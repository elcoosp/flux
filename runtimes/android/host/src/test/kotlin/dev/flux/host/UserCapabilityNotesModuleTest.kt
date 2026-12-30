package dev.flux.host

import dev.flux.host.signal.SignalGraph
import dev.flux.host.vm.CapabilityRegistry
import dev.flux.host.vm.FluxBytecodeVM
import dev.flux.host.vm.FluxValue
import dev.flux.host.vm.NotesModule
import dev.flux.host.vm.PermissionChecker
import dev.flux.host.vm.VmErrorKind
import dev.flux.host.vm.VmResult
import dev.flux.host.wire.helloFrameBytes
import java.nio.file.Files
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertFalse
import org.junit.jupiter.api.Assertions.assertNotNull
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Test

/**
 * FLUX-046 — the reference wrapper (a user-authored native-module capability)
 * registered + called on the Kotlin host, asserting the REAL native
 * side-effect the row's Testing Decisions pin: the wrapped platform file SDK
 * writes bytes that persist across module instances.
 */
class UserCapabilityNotesModuleTest {
    /** A real temp directory; the notes file inside it is the side effect. */
    private fun tempDir() = Files.createTempDirectory("flux-flux046-notes").toFile().also { it.deleteOnExit() }

    @Test
    fun `add writes real bytes that a fresh instance reads back`() {
        val dir = tempDir()
        val writer = NotesModule(dir)
        assertEquals(0, writer.count(), "a fresh module starts empty")
        assertTrue(writer.add(0x1234u), "Notes.add returns success on a real append")
        assertTrue(writer.add(0x5678u))

        // The REAL side effect: the file exists on disk and carries the notes
        // (string capability args arrive interned — ADR-0028 — so the record
        // carries the wire string id the call actually transported).
        val file = java.io.File(dir, "flux-notes.jsonl")
        assertTrue(file.isFile, "the wrapper must create <dir>/flux-notes.jsonl on disk")
        val bytes = file.readBytes()
        assertTrue(bytes.size > 0, "the append wrote real bytes")
        val raw = file.readText(Charsets.UTF_8)
        assertTrue(raw.contains("\"note_id\":4660"), "the record carries the note id: $raw")
        assertTrue(raw.contains("\"note_id\":22136"), "the second record carries its id: $raw")

        // A freshly constructed module (the persisted-data contract) reads them.
        val reader = NotesModule(dir)
        assertEquals(2, reader.count(), "count() reads the persisted records back")
    }

    @Test
    fun `registry entries resolve under the derived user-band ids`() {
        val notes = NotesModule(tempDir())
        val registry = CapabilityRegistry.fromEntries(notes.registryEntries())
        assertNotNull(
            registry.lookup(notes.capabilityId, notes.methodId("add")),
            "the wrapper registers `add` under deriveCapabilityId(\"Notes\")",
        )
        assertNotNull(
            registry.lookup(notes.capabilityId, notes.methodId("count")),
            "the wrapper registers `count` under its derived method id",
        )
    }

    /** CALL_CAP r1, (Notes, add), args=r0 ; HALT — the exact wire ids the compiler emits. */
    private fun callAddBytecode(notes: NotesModule): ByteArray =
        byteArrayOf(
            0x90.toByte(), // CALL_CAP
            1, // result reg r1
            *notes.capabilityId.toByteArray(),
            *notes.methodId("add").toByteArray(),
            0, // args reg r0
            0x00, // HALT
        )

    @Test
    fun `CALL_CAP dispatches the registered wrapper and performs the side effect`() {
        val dir = tempDir()
        val notes = NotesModule(dir)
        val registry = CapabilityRegistry.fromEntries(notes.registryEntries())
        val signals = SignalGraph()

        val payload =
            FluxValue.RecordVal(
                listOf(
                    FluxValue.Field(0u.toUShort(), FluxValue.StrVal(0xABCDu)),
                ),
            )
        val result =
            FluxBytecodeVM.run(
                callAddBytecode(notes),
                signals,
                payload,
                capabilities = registry,
            )

        assertTrue(result is VmResult.Success, "a registered user capability dispatches: $result")
        val outcome = (result as VmResult.Success).outcome
        val cellId = (outcome.registers[1] as? FluxValue.IntVal)?.value
        assertNotNull(cellId, "r1 receives the result-cell id")
        assertEquals(
            FluxValue.BoolVal(true),
            signals.read(cellId!!.toUInt()),
            "the impl settles the result cell with the real append's success",
        )
        assertEquals(1, NotesModule(dir).count(), "the dispatch wrote the real file record")
    }

    @Test
    fun `denied native grant faults the user capability as CAPABILITY_DENIED`() {
        val notes = NotesModule(tempDir())
        val registry = CapabilityRegistry.fromEntries(notes.registryEntries())
        val signals = SignalGraph()

        val result =
            FluxBytecodeVM.run(
                callAddBytecode(notes),
                signals,
                FluxValue.NullVal,
                capabilities = registry,
                permissions = PermissionChecker { _ -> false },
            )

        assertTrue(result is VmResult.Failure, "a denied grant must fault, never resolve")
        assertEquals(
            VmErrorKind.CAPABILITY_DENIED,
            (result as VmResult.Failure).kind,
            "the escape hatch never bypasses the gate (FLUX-046 Implementation Decisions)",
        )
        assertEquals(0, NotesModule(tempDir()).count(), "no side effect happened on a denied call")
    }

    @Test
    fun `hello advertisement includes the registered user module`() {
        val notes = NotesModule(tempDir())
        val bytes =
            helloFrameBytes(
                "android",
                "test",
                null,
                userModules = listOf(notes.advertised()),
            )

        // Parse the Hello frame just far enough to count caps and find the
        // user triple: magic(4) | version(1) | kind(1) | platform(len+bytes)
        // | device(len+bytes) | cap_count(u16 LE) | cap triples.
        val buf = java.nio.ByteBuffer.wrap(bytes).order(java.nio.ByteOrder.LITTLE_ENDIAN)
        buf.getInt() // magic
        buf.get() // version
        buf.get() // kind
        fun readStr(): String {
            val len = buf.int
            val arr = ByteArray(len)
            buf.get(arr)
            return String(arr, Charsets.UTF_8)
        }
        readStr() // platform
        readStr() // device
        val capCount = buf.get().toInt() and 0xFF or ((buf.get().toInt() and 0xFF) shl 8)
        assertTrue(capCount > 15, "the framework table (15) plus the user module: $capCount")

        var found = false
        repeat(capCount) {
            val name = readStr()
            val version = buf.int
            val featureCount =
                buf.get().toInt() and 0xFF or ((buf.get().toInt() and 0xFF) shl 8)
            val features = (0 until featureCount).map { readStr() }
            if (name == "Notes") {
                found = true
                assertEquals(notes.capabilityId, version.toUInt(), "the user module advertises its DERIVED id")
                assertEquals(listOf("add", "count"), features)
            }
        }
        assertTrue(found, "the Hello frame must advertise the registered user module")
    }

    @Test
    fun `unregistered user module faults rather than resolving`() {
        val notes = NotesModule(tempDir())
        val signals = SignalGraph()
        val result =
            FluxBytecodeVM.run(
                callAddBytecode(notes),
                signals,
                FluxValue.NullVal,
                capabilities = CapabilityRegistry.EMPTY,
            )
        assertTrue(result is VmResult.Failure, "the band alone admits nothing")
        assertEquals(
            VmErrorKind.TYPE_MISMATCH,
            (result as VmResult.Failure).kind,
            "an unregistered (capId, methodId) is the registry miss contract",
        )
        assertFalse(java.io.File(tempDir(), "flux-notes.jsonl").exists())
    }
}

private fun UInt.toByteArray(): ByteArray = byteArrayOf(
    (this.toInt() and 0xFF).toByte(),
    ((this.toInt() shr 8) and 0xFF).toByte(),
    ((this.toInt() shr 16) and 0xFF).toByte(),
    ((this.toInt() shr 24) and 0xFF).toByte(),
)

private fun UShort.toByteArray(): ByteArray = byteArrayOf(
    (this.toInt() and 0xFF).toByte(),
    ((this.toInt() shr 8) and 0xFF).toByte(),
)
