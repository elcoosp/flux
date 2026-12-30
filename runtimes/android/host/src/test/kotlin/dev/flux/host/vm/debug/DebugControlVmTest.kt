package dev.flux.host.vm.debug

import dev.flux.host.vm.FluxBytecodeVM
import dev.flux.host.vm.FluxBytecodeVM.RunResult
import dev.flux.host.vm.FluxValue
import dev.flux.host.vm.InMemorySignals
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertNull
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.AfterEach
import org.junit.jupiter.api.BeforeEach
import org.junit.jupiter.api.Test

/**
 * FLUX-062: the DevTools VM-execution gate at the interpreter level — the
 * host-side consumer of the `0x11` DebugCommand frames (ADR-0039).
 *
 * Pins the wire contract's exact semantics on the shared interpreter tail
 * (`Interp.execTail`): `Pause` suspends BEFORE the next instruction (no
 * telemetry, no state change), `Resume` completes the parked run bit-for-bit,
 * `Step` executes EXACTLY ONE instruction ("execute exactly one VM
 * instruction, then pause"), and `SetBreakpoint` suspends before the
 * instruction AT the offset. These are the same commands the devserver relay
 * delivers (ADR-0039) and the Rust `DebugCommand` codec encodes.
 */
class DebugControlVmTest {
    /** LOAD_INT_CONST r0, 7 · WRITE_SIGNAL 5, r0 · HALT — offsets 0 / 10 / 15. */
    private val program =
        byteArrayOf(
            0xB0.toByte(), 0, 7, 0, 0, 0, 0, 0, 0, 0, // LOAD_INT_CONST r0, 7
            0x11.toByte(), 5, 0, 0, 0, 0, // WRITE_SIGNAL signal 5, r0 (signal_id u32, then reg)
            0x00, // HALT
        )

    @BeforeEach
    fun resetGate() {
        DebugControl.reset()
        TelemetryBridge.sink = null
        TelemetryBridge.takePending()
    }

    @AfterEach
    fun resetGateAfter() {
        // The gate is a process-wide singleton: a leak past this class would
        // silently reroute other suites' `dispatch` through the resumable path.
        DebugControl.reset()
        TelemetryBridge.sink = null
        TelemetryBridge.takePending()
    }

    @Test
    fun `pause suspends before the first instruction`() {
        DebugControl.apply(DebugCommand.Pause)
        val result = FluxBytecodeVM.runResumable(program, InMemorySignals(), FluxValue.NullVal)
        assertTrue(result is RunResult.Suspended, "a paused run must suspend, not run on")
        val suspended = result as RunResult.Suspended
        assertTrue(suspended.state.debug, "the suspension must be a debug boundary, not an AWAIT")
        assertEquals(0, suspended.state.resumeIndex, "no instruction may execute while paused")
    }

    @Test
    fun `resume completes the parked run and writes the signal`() {
        val signals = InMemorySignals()
        DebugControl.apply(DebugCommand.Pause)
        val suspended = FluxBytecodeVM.runResumable(program, signals, FluxValue.NullVal) as RunResult.Suspended
        assertNull(signals.read(5u), "a parked run must not have written the signal yet")
        DebugControl.apply(DebugCommand.Resume)
        val done = FluxBytecodeVM.resume(suspended.state, signals, suspended.state.registers[0])
        assertTrue(done is RunResult.Halt, "resuming the parked run must complete it")
        assertEquals(FluxValue.IntVal(7), signals.read(5u), "the resumed run applies its writes")
    }

    @Test
    fun `step executes exactly one instruction then pauses again`() {
        val signals = InMemorySignals()
        DebugControl.apply(DebugCommand.Step)
        val first = FluxBytecodeVM.runResumable(program, signals, FluxValue.NullVal) as RunResult.Suspended
        assertTrue(first.state.debug)
        assertEquals(1, first.state.resumeIndex, "exactly the LOAD_INT_CONST executed")
        assertNull(signals.read(5u), "the WRITE_SIGNAL has not executed yet")
        DebugControl.apply(DebugCommand.Step)
        val second = FluxBytecodeVM.resume(first.state, signals, first.state.registers[0]) as RunResult.Suspended
        assertEquals(2, second.state.resumeIndex, "the WRITE_SIGNAL executed, HALT not reached")
        assertEquals(FluxValue.IntVal(7), signals.read(5u))
        DebugControl.apply(DebugCommand.Resume)
        assertTrue(FluxBytecodeVM.resume(second.state, signals, second.state.registers[0]) is RunResult.Halt)
    }

    @Test
    fun `breakpoint suspends before the instruction at the offset`() {
        val signals = InMemorySignals()
        DebugControl.apply(DebugCommand.SetBreakpoint(10u))
        val suspended = FluxBytecodeVM.runResumable(program, signals, FluxValue.NullVal) as RunResult.Suspended
        assertTrue(suspended.state.debug)
        assertEquals(1, suspended.state.resumeIndex, "the instruction AT offset 10 has not executed")
        assertNull(signals.read(5u))
        DebugControl.apply(DebugCommand.Resume)
        // The breakpoint stays armed: the resumed run re-suspends at the same
        // offset until the debugger clears it.
        val rehit = FluxBytecodeVM.resume(suspended.state, signals, suspended.state.registers[0]) as RunResult.Suspended
        assertEquals(1, rehit.state.resumeIndex, "the armed breakpoint suspends the resumed run too")
        DebugControl.apply(DebugCommand.ClearBreakpoint(10u))
        DebugControl.apply(DebugCommand.Resume)
        assertTrue(FluxBytecodeVM.resume(rehit.state, signals, rehit.state.registers[0]) is RunResult.Halt)
    }

    @Test
    fun `clear breakpoint lets the run reach halt`() {
        DebugControl.apply(DebugCommand.SetBreakpoint(10u))
        DebugControl.apply(DebugCommand.ClearBreakpoint(10u))
        val result = FluxBytecodeVM.runResumable(program, InMemorySignals(), FluxValue.NullVal)
        assertTrue(result is RunResult.Halt, "a cleared breakpoint must not suspend")
    }

    @Test
    fun `paused runs emit no instruction telemetry until resumed`() {
        val signals = InMemorySignals()
        val emitted = mutableListOf<TelemetryEvent>()
        TelemetryBridge.sink = VMTelemetrySink { emitted.add(it) }
        DebugControl.apply(DebugCommand.Pause)
        val suspended = FluxBytecodeVM.runResumable(program, signals, FluxValue.NullVal) as RunResult.Suspended
        assertTrue(TelemetryBridge.takePending().isEmpty(), "no VmStep may be emitted while paused")
        DebugControl.apply(DebugCommand.Resume)
        FluxBytecodeVM.resume(suspended.state, signals, suspended.state.registers[0])
        val steps = TelemetryBridge.takePending().filterIsInstance<TelemetryEvent.VmStep>()
        assertEquals(2, steps.size, "the resumed run emits exactly the two executed instructions")
        assertEquals(0u, steps[0].bytecodeOffset)
        assertEquals(10u, steps[1].bytecodeOffset)
    }

    @Test
    fun `gate stays inert until the first command arrives`() {
        // No command has been applied: the interpreter must behave exactly like
        // the oracle (the release-cost contract, ADR-0040).
        assertTrue(!DebugControl.enabled)
        val result = FluxBytecodeVM.runResumable(program, InMemorySignals(), FluxValue.NullVal)
        assertTrue(result is RunResult.Halt)
        assertTrue(!DebugControl.enabled, "a plain run must never arm the gate")
    }
}
