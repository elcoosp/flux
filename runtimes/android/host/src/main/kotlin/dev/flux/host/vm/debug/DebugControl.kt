package dev.flux.host.vm.debug

import java.util.Collections
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.ConcurrentLinkedQueue
import java.util.concurrent.atomic.AtomicBoolean

/**
 * The DevTools VM-execution gate (FLUX-062): the host-side consumer of the
 * `0x11` `DebugCommand` frames (ADR-0039). `Pause`/`Resume`/`Step` and the
 * breakpoint commands gate the shared interpreter tail (`Interp.execTail`) at
 * instruction granularity — exactly the wire contract's "execute exactly one
 * VM instruction, then pause" — while the executor parks the debug-suspended
 * continuations and [Resume] drains them.
 *
 * `RequestSnapshot` never reaches this gate: the executor glue owns the
 * signal store, so it answers the ADR-0042 base-state request directly
 * (`FluxExecutorDebug.applyDebugCommand`) through the existing telemetry path.
 *
 * Release-cost model mirrors [TelemetryBridge] / ADR-0040: [enabled] stays
 * `false` until the first decoded command arrives, so the interpreter's
 * per-instruction check is one boolean read and the whole object stays inert
 * in release builds (no device ever sends itself a command).
 */
public object DebugControl {
    /** Whether a debugger has ever sent a command (the gate's release cut-out). */
    @Volatile
    public var enabled: Boolean = false
        private set

    private val paused = AtomicBoolean(false)
    private val stepArmed = AtomicBoolean(false)
    private val breakpoints: MutableSet<UInt> = Collections.newSetFromMap(ConcurrentHashMap())
    private val parked = ConcurrentLinkedQueue<() -> Unit>()

    /** Applies a decoded DevTools command (the `0x11` consumer). */
    public fun apply(command: DebugCommand) {
        enabled = true
        when (command) {
            DebugCommand.Pause -> paused.set(true)
            DebugCommand.Resume -> {
                paused.set(false)
                drainParked()
            }
            DebugCommand.Step -> {
                // Execute exactly one instruction — of the front parked
                // continuation when one exists, else of the next dispatch —
                // then pause again (the `suspendAfterStep` gate re-pauses).
                stepArmed.set(true)
                paused.set(false)
                drainParked(limit = 1)
            }
            is DebugCommand.SetBreakpoint -> breakpoints.add(command.bytecodeOffset)
            is DebugCommand.ClearBreakpoint -> breakpoints.remove(command.bytecodeOffset)
            // Answered by the executor glue (it owns the signal store); the
            // gate only records that a debugger is attached.
            DebugCommand.RequestSnapshot -> Unit
        }
    }

    /**
     * Interpreter gate, consulted BEFORE fetching the instruction at
     * [bytecodeOffset]: suspend when paused or parked on a breakpoint at this
     * offset (the instruction has not executed; a later resume re-fetches it).
     */
    public fun suspendBefore(bytecodeOffset: UInt): Boolean = enabled && (paused.get() || breakpoints.contains(bytecodeOffset))

    /**
     * Interpreter gate, consulted AFTER one executed instruction: suspends
     * exactly when a `Step` armed this instruction, re-arming `Pause` so the
     * run halts again at the next boundary ("one instruction, then pause").
     */
    public fun suspendAfterStep(): Boolean {
        if (!enabled) return false
        val stepped = stepArmed.getAndSet(false)
        if (stepped) paused.set(true)
        return stepped
    }

    /**
     * Parks a debug-suspended continuation. The executor builds the closure —
     * it owns the signal store, string resolver and capability registry the
     * resume needs — and [Resume]/[DebugCommand.Step] run it.
     */
    public fun park(resume: () -> Unit) {
        parked.add(resume)
    }

    /** Number of continuations currently parked (diagnostics / tests). */
    public fun parkedCount(): Int = parked.size

    /** Runs up to [limit] parked continuations in arrival order. */
    private fun drainParked(limit: Int = Int.MAX_VALUE) {
        repeat(limit) {
            val next = parked.poll() ?: return
            next()
        }
    }

    /**
     * Test/driver reset: clears every gate so suites (and a detached
     * debugger's leftovers) never leak state into an unrelated run.
     */
    public fun reset() {
        paused.set(false)
        stepArmed.set(false)
        breakpoints.clear()
        parked.clear()
        enabled = false
    }
}
