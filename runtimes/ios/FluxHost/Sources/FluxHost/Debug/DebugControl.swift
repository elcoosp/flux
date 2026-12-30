//  DebugControl.swift
//  The DevTools VM-execution gate (FLUX-062): the host-side consumer of the
//  `0x11` `DebugCommand` frames (ADR-0039). `pause`/`resume`/`step` and the
//  breakpoint commands gate the shared interpreter tail
//  (`FluxBytecodeVM.execTailWith`) at instruction granularity — exactly the
//  wire contract's "execute exactly one VM instruction, then pause" — while
//  the executor parks the debug-suspended continuations and `resume` drains
//  them. The Kotlin mirror is `dev.flux.host.vm.debug.DebugControl`.
//
//  `requestSnapshot` never reaches this gate: the executor glue owns the
//  signal graph, so it answers the ADR-0042 base-state request directly
//  (`FluxExecutorDebug.applyDebugCommand`) through the existing telemetry path.
//
//  Release-cost model mirrors `fluxDevtoolsSink` / ADR-0040: `enabled` stays
//  `false` until the first decoded command arrives, so the interpreter's
//  per-instruction check is one boolean read and the whole gate stays inert in
//  release builds (no device ever sends itself a command).

import Foundation

/// The gate state (see `fluxDebugGate` for the release-cost contract).
public final class DebugGate {
    /// Whether a debugger has ever sent a command (the gate's release cut-out).
    public private(set) var enabled: Bool = false

    private var paused = false
    private var stepArmed = false
    private var breakpoints: Set<UInt32> = []
    private var parked: [() -> Void] = []

    public init() {}

    /// Applies a decoded DevTools command (the `0x11` consumer).
    public func apply(_ command: DebugCommand) {
        enabled = true
        switch command {
        case .pause:
            paused = true
        case .resume:
            paused = false
            drainParked(limit: Int.max)
        case .step:
            // Execute exactly one instruction — of the front parked
            // continuation when one exists, else of the next dispatch — then
            // pause again (the after-step gate re-pauses).
            stepArmed = true
            paused = false
            drainParked(limit: 1)
        case let .setBreakpoint(bytecodeOffset):
            breakpoints.insert(bytecodeOffset)
        case let .clearBreakpoint(bytecodeOffset):
            breakpoints.remove(bytecodeOffset)
        // Answered by the executor glue (it owns the signal graph); the gate
        // only records that a debugger is attached.
        case .requestSnapshot:
            break
        }
    }

    /// Interpreter gate, consulted BEFORE fetching the instruction at
    /// `bytecodeOffset`: suspend when paused or parked on a breakpoint at this
    /// offset (the instruction has not executed; a later resume re-fetches it).
    public func suspendBefore(_ bytecodeOffset: UInt32) -> Bool {
        enabled && (paused || breakpoints.contains(bytecodeOffset))
    }

    /// Interpreter gate, consulted AFTER one executed instruction: suspends
    /// exactly when a `step` armed this instruction, re-arming `pause` so the
    /// run halts again at the next boundary ("one instruction, then pause").
    public func suspendAfterStep() -> Bool {
        guard enabled else { return false }
        let stepped = stepArmed
        if stepped {
            stepArmed = false
            paused = true
        }
        return stepped
    }

    /// Parks a debug-suspended continuation. The executor builds the closure —
    /// it owns the signal graph, string table and capability registry the
    /// resume needs — and `resume`/`step` run it.
    public func park(_ resume: @escaping () -> Void) {
        parked.append(resume)
    }

    /// Number of continuations currently parked (diagnostics / tests).
    public var parkedCount: Int { parked.count }

    /// Runs up to `limit` parked continuations in arrival order.
    private func drainParked(limit: Int) {
        for _ in 0..<limit {
            guard !parked.isEmpty else { return }
            parked.removeFirst()()
        }
    }

    /// Test/driver reset: clears every gate so suites (and a detached
    /// debugger's leftovers) never leak state into an unrelated run.
    public func reset() {
        paused = false
        stepArmed = false
        breakpoints.removeAll()
        parked.removeAll()
        enabled = false
    }
}

/// The process-wide DevTools execution gate.
///
/// Marked `nonisolated(unsafe)` following the `fluxDevtoolsSink` idiom: every
/// access is externally synchronized on the reactive main thread — `apply`
/// runs through the executor's frame intake (`handleFrame`, main actor) and
/// the interpreter reads the gate from the same actor-confined evaluation —
/// so the Swift 6 concurrency checker's global-mutable state rule does not
/// apply.
nonisolated(unsafe) public let fluxDebugGate = DebugGate()
