//  VMProgramTypes.swift
//  Program-context types of the native Flux VM (Appendix E): the signal
//  graph protocol, the in-memory store, and the run/continuation results.
//
//  Split out of the former monolithic `FluxBytecodeVM.swift` (FLUX-088
//  slice 12); the bodies are verbatim. The interpreter entry points live in
//  `FluxBytecodeVM.swift` / `VMResume.swift` / `VMDispatchTable.swift`, the
//  per-opcode-family steppers in `VMOps*.swift` + `VMCapability.swift`, and
//  the shared value helpers in `VMHelpers.swift`.

import Foundation

/// The signal graph a handler reads from and writes to.
public protocol SignalStore {
    /// Returns the current value of `id`, or `nil` if unbound.
    func read(_ id: UInt32) -> FluxValue?
    /// Writes `value` into `id`.
    mutating func write(_ id: UInt32, _ value: FluxValue)
    /// Allocates a fresh, unbound signal id for a new capability result cell
    /// (ADR-0045). Drawn from a high ceiling so it never collides with the low,
    /// fixed ids handlers and golden vectors use (e.g. 99).
    mutating func allocateCell() -> UInt32
    /// Returns the reactive `CellState` of `id`, defaulting to `.ready`.
    func cellState(_ id: UInt32) -> CellState
    /// Marks `id` as `.pending` (an async capability has started).
    mutating func markPending(_ id: UInt32)
    /// Resolves `id` to `value`, marking it `.ready` (an async capability finished).
    mutating func resolveCell(_ id: UInt32, _ value: FluxValue)
    /// Returns every written signal as a sorted `(id, value)` list.
    func snapshot() -> [(UInt32, FluxValue)]
}

/// In-memory `SignalStore` used by tests, the reconciler and the dev server.
///
/// A value type (not a class) so it can cross queue boundaries safely: the
/// executor reassigns its copy after each handler dispatch.
struct InMemorySignals: SignalStore {
    private var store: [UInt32: FluxValue]
    /// Reactive state of each cell (ADR-0045). A `write`/ `resolveCell` resolves a
    /// cell to `.ready`; an async capability marks its cell `.pending` until the
    /// host resolves it.
    private var cellStates: [UInt32: CellState]
    /// Monotonic id source for `allocateCell`, drawn from a high ceiling so it
    /// never collides with fixed ids like 99.
    private var nextCell: UInt32 = 1_000_000

    init(store: [UInt32: FluxValue] = [:]) {
        self.store = store
        self.cellStates = [:]
    }

    func read(_ id: UInt32) -> FluxValue? { store[id] }

    mutating func write(_ id: UInt32, _ value: FluxValue) {
        store[id] = value
        cellStates[id] = .ready
    }

    mutating func allocateCell() -> UInt32 {
        nextCell &+= 1
        return nextCell
    }

    func cellState(_ id: UInt32) -> CellState {
        cellStates[id] ?? .ready
    }

    mutating func markPending(_ id: UInt32) {
        cellStates[id] = .pending
    }

    mutating func resolveCell(_ id: UInt32, _ value: FluxValue) {
        store[id] = value
        cellStates[id] = .ready
    }

    func snapshot() -> [(UInt32, FluxValue)] {
        store.map { ($0.key, $0.value) }.sorted { $0.0 < $1.0 }
    }
}

/// Result of running a handler to completion.
struct VmOutcome {
    /// Final values of all signal cells that were written, sorted by id.
    let signals: [(UInt32, FluxValue)]
    /// Final values of the 16 registers (r0 = entry payload, r15 = remaining gas).
    let registers: [FluxValue]
    /// Number of non-`HALT` instructions executed (ADR-0021).
    let gasUsed: UInt32
}

/// The captured continuation of a suspended handler (ADR-0044, MLP v2 async).
///
/// The VM is a flat register machine with no call stack, so a suspend is exactly its
/// live interpreter state: the next instruction offset, the register file, the
/// remaining gas, and the snapshot of signal cells written before the `AWAIT`.
/// `FluxBytecodeVM.resume` re-enters the interpreter at `resumeOffset` with the
/// delivered value placed in `r0`. This is a value type so it can cross the executor's
/// background→main queue boundary safely.
struct SuspendState {
    /// The original bytecode program, re-decoded on resume so the tail can be
    /// executed from `resumeOffset` without the caller retaining the bytes.
    let program: [UInt8]
    /// Byte offset of the instruction to execute on resume (the byte after `AWAIT`).
    let resumeOffset: UInt32
    /// Register file at the point of suspension.
    let registers: [FluxValue]
    /// Remaining gas at the point of suspension; continues decrementing on resume.
    let gasRemaining: UInt32
    /// Signal cells written before the suspend, replayed into the graph on resume.
    let signals: [(UInt32, FluxValue)]
    /// The register holding the awaited future handle at suspension. The executor
    /// reads `registers[futureReg]` to obtain the future to resolve (ADR-0044).
    /// A DevTools pause/step/breakpoint suspension (`debug`, FLUX-062) has none.
    let futureReg: UInt8
    /// `true` = a DevTools pause/step/breakpoint boundary (FLUX-062), not an
    /// `AWAIT`: the executor parks the continuation instead of resolving a future.
    let debug: Bool
}

/// The result of a resumable handler dispatch (ADR-0044).
enum RunResult {
    /// The handler ran to `HALT`.
    case halt(VmOutcome)
    /// The handler suspended at an `AWAIT`; resume it with `FluxBytecodeVM.resume`.
    case suspended(SuspendState)
}

/// The outcome of executing one instruction inside an interpreter loop
/// (the Swift mirror of the Kotlin host's `StepResult` and the Rust oracle's
/// `ControlFlow`). `.proceed` advances `ip` to the next instruction, `.jump`
/// replaces it with a resolved program index (branches), and `.suspend` parks
/// the handler at an `AWAIT` (ADR-0044; only the resumable loop produces it).
enum VMStep {
    /// Continue with the following instruction.
    case proceed
    /// Continue at the given program index (a taken branch).
    case jump(Int)
    /// Park the handler at an `AWAIT` with the captured continuation.
    case suspend(SuspendState)
}
