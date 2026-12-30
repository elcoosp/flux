package dev.flux.host.wire

import dev.flux.host.vm.debug.DebugCommand
import dev.flux.host.vm.debug.DebugCommandFrame
import dev.flux.host.vm.debug.toFrameBytes
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Test
import org.junit.jupiter.api.assertThrows

/**
 * FLUX-062: the `0x11` DebugCommand decode arm (Appendix D §D.12, ADR-0039) —
 * the wire half of the DevTools → host control path. The host previously
 * rejected this frame kind as unknown (a red WIRE banner per command); the
 * decoder must now round-trip every command variant bit-for-bit against the
 * host-side encoder (`DebugCommand.toFrameBytes`, the same layout the Rust
 * `flux-ir-serde` codec and the Swift host use), and fail closed on a
 * malformed or foreign frame exactly like the tree-frame decoder
 * (FLUX-050 / ADR-0056).
 */
class FrameDeserializerDebugTest {
    private val version = FrameDeserializer.PROTOCOL_VERSION

    @Test
    fun `round trips every command variant`() {
        val commands =
            listOf(
                1u to DebugCommand.Pause,
                2u to DebugCommand.Resume,
                3u to DebugCommand.Step,
                4u to DebugCommand.SetBreakpoint(24u),
                5u to DebugCommand.ClearBreakpoint(40u),
                6u to DebugCommand.RequestSnapshot,
            )
        for ((commandId, command) in commands) {
            val bytes = command.toFrameBytes(commandId, version = version)
            assertEquals(FrameDeserializer.FRAME_DEBUG_COMMAND, bytes[5].toUByte(), "header kind must be 0x11")
            val decoded = FrameDeserializer.deserializeDebugCommand(bytes)
            assertEquals(DebugCommandFrame(commandId, command), decoded)
        }
    }

    @Test
    fun `rejects an unknown command tag`() {
        val bytes = DebugCommand.Pause.toFrameBytes(1u, version = version).copyOf()
        assertEquals(0x01, bytes[12], "the payload tag byte sits right after the 12-byte header")
        bytes[12] = 0x07
        assertThrows<WireError> { FrameDeserializer.deserializeDebugCommand(bytes) }
    }

    @Test
    fun `rejects a non-command frame kind`() {
        val bytes = DebugCommand.Pause.toFrameBytes(1u, version = version).copyOf()
        bytes[5] = 0x10 // Telemetry: a Host → Server frame, never valid DevTools → host
        assertThrows<WireError> { FrameDeserializer.deserializeDebugCommand(bytes) }
    }

    @Test
    fun `rejects an unsupported protocol version fail closed`() {
        val bytes = DebugCommand.Pause.toFrameBytes(1u, version = 0x01u)
        assertThrows<WireError> { FrameDeserializer.deserializeDebugCommand(bytes) }
    }
}
