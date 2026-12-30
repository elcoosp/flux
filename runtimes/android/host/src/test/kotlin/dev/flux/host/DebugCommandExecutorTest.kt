package dev.flux.host

import dev.flux.host.shadow.ShadowTree
import dev.flux.host.signal.SignalGraph
import dev.flux.host.transport.MockTransport
import dev.flux.host.vm.FluxValue
import dev.flux.host.vm.debug.DebugCommand
import dev.flux.host.vm.debug.DebugControl
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertNull
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.AfterEach
import org.junit.jupiter.api.BeforeEach
import org.junit.jupiter.api.Test

/**
 * FLUX-062: the DevTools → host command loop END TO END at the executor level —
 * the consumer seam the `0x11` relay delivers into. A debugger's `Pause` must
 * park a live dispatch at its instruction boundary (no signal writes, no
 * telemetry); `Resume` drains the parked continuation to completion; and the
 * v1 `dispatch` entry routes through the resumable path while attached instead
 * of surfacing the suspension as `INVALID_DISPATCH`.
 *
 * `dispatchAsync` runs confined to [ReactiveDispatcher.dispatcher] (mirroring how
 * production `dispatch` launches it on `reactiveScope`), so each test `launch`es
 * it on that dispatcher (the `AsyncResolverTest` harness pattern).
 */
@OptIn(ExperimentalCoroutinesApi::class)
class DebugCommandExecutorTest {
    /** LOAD_INT_CONST r0, 7 · WRITE_SIGNAL 5, r0 · HALT — one observable write. */
    private val handler =
        byteArrayOf(
            0xB0.toByte(), 0, 7, 0, 0, 0, 0, 0, 0, 0, // LOAD_INT_CONST r0, 7
            0x11.toByte(), 5, 0, 0, 0, 0, // WRITE_SIGNAL signal 5, r0 (signal_id u32, then reg)
            0x00, // HALT
        )

    private val stdlibEntries =
        (100u..106u).zip(listOf("column", "text", "button", "row", "textinput", "screen", "router"))

    @BeforeEach
    fun resetGate() {
        DebugControl.reset()
    }

    @AfterEach
    fun resetGateAfter() {
        // The gate is a process-wide singleton: a leak past this class would
        // silently reroute other suites' `dispatch` through the resumable path.
        DebugControl.reset()
    }

    private fun executor(
        dispatcher: ReactiveDispatcher,
        signals: SignalGraph,
    ): FluxExecutor {
        val tree = ShadowTree(AdapterRegistry.fromStringTable(stdlibEntries.map { (id, k) -> StringTableEntry(id, k) }))
        val executor =
            FluxExecutor(
                tree,
                signals,
                MockTransport(),
                vmScope = kotlinx.coroutines.test.TestScope(dispatcher.dispatcher),
                reactiveDispatcher = dispatcher,
            )
        executor.registerClosure(1u, handler)
        return executor
    }

    @Test
    fun `pause parks a live dispatch until resume drains it`() =
        runTest {
            val dispatcher = ReactiveDispatcher.test(StandardTestDispatcher(testScheduler))
            val signals = SignalGraph()
            val executor = executor(dispatcher, signals)

            DebugControl.apply(DebugCommand.Pause)
            launch(dispatcher.dispatcher) { executor.dispatchAsync(1u, FluxValue.NullVal) }
            runCurrent()
            assertNull(signals.read(5u), "a paused dispatch must not write its signal")
            assertTrue(DebugControl.parkedCount() >= 1, "the continuation must be parked, not lost")

            DebugControl.apply(DebugCommand.Resume)
            runCurrent()
            assertEquals(FluxValue.IntVal(7), signals.read(5u), "Resume must drain the parked run to HALT")
            assertEquals(0, DebugControl.parkedCount())
        }

    @Test
    fun `v1 dispatch routes through the resumable path while attached`() =
        runTest {
            val dispatcher = ReactiveDispatcher.test(StandardTestDispatcher(testScheduler))
            val signals = SignalGraph()
            val executor = executor(dispatcher, signals)

            DebugControl.apply(DebugCommand.Pause)
            executor.dispatch(1u)
            runCurrent()
            assertNull(signals.read(5u), "the v1 entry must park too, not fault INVALID_DISPATCH")

            DebugControl.apply(DebugCommand.Resume)
            runCurrent()
            assertEquals(FluxValue.IntVal(7), signals.read(5u))
        }

    @Test
    fun `step drives a paused dispatch one instruction at a time`() =
        runTest {
            val dispatcher = ReactiveDispatcher.test(StandardTestDispatcher(testScheduler))
            val signals = SignalGraph()
            val executor = executor(dispatcher, signals)

            DebugControl.apply(DebugCommand.Pause)
            launch(dispatcher.dispatcher) { executor.dispatchAsync(1u, FluxValue.NullVal) }
            runCurrent()
            assertNull(signals.read(5u))

            // One step executes the LOAD_INT_CONST; the write is still pending.
            DebugControl.apply(DebugCommand.Step)
            runCurrent()
            assertNull(signals.read(5u), "one step must execute exactly one instruction")
            assertTrue(DebugControl.parkedCount() >= 1, "the stepped continuation re-parks")

            // The next step executes the WRITE_SIGNAL.
            DebugControl.apply(DebugCommand.Step)
            runCurrent()
            assertEquals(FluxValue.IntVal(7), signals.read(5u), "the second step executes the write")

            DebugControl.apply(DebugCommand.Resume)
            runCurrent()
            assertEquals(0, DebugControl.parkedCount(), "the run reached HALT")
        }
}
