//  DebugControlVmTests.swift
//  FLUX-062: the DevTools VM-execution gate at the interpreter level — the
//  host-side consumer of the `0x11` DebugCommand frames (ADR-0039). Pins the
//  wire contract's exact semantics on the shared interpreter tail
//  (`execTailWith`): `pause` suspends BEFORE the next instruction (no state
//  change), `resume` completes the parked run bit-for-bit, `step` executes
//  EXACTLY ONE instruction ("execute exactly one VM instruction, then pause"),
//  and `setBreakpoint` suspends before the instruction AT the offset. The
//  Kotlin mirror is `DebugControlVmTest`; the devserver relay (ADR-0039)
//  delivers these commands over the host's `:7331` socket.

import XCTest

@testable import FluxHost

final class DebugControlVmTests: XCTestCase {
    /// LOAD_INT_CONST r0, 7 · WRITE_SIGNAL 5, r0 · HALT — offsets 0 / 10 / 15.
    private let program: [UInt8] = [
        0xB0, 0x00, 0x07, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, // LOAD_INT_CONST r0, 7
        0x11, 0x05, 0x00, 0x00, 0x00, 0x00, // WRITE_SIGNAL signal 5, r0 (signal_id u32, then reg)
        0x00, // HALT
    ]

    override func setUp() {
        fluxDebugGate.reset()
    }

    override func tearDown() {
        // The gate is a process-wide singleton: a leak past this suite would
        // silently suspend other suites' VM runs at stale breakpoints.
        fluxDebugGate.reset()
    }

    func testPauseSuspendsBeforeTheFirstInstruction() {
        fluxDebugGate.apply(.pause)
        var graph = SignalGraph()
        let result = FluxBytecodeVM.runResumable(program, signals: &graph, payload: .null)
        guard case let .success(.suspended(state)) = result else {
            XCTFail("a paused run must suspend, not run on: \(String(describing: result))")
            return
        }
        XCTAssertTrue(state.debug, "the suspension must be a debug boundary, not an AWAIT")
        XCTAssertEqual(Int(state.resumeOffset), 0, "no instruction may execute while paused")
    }

    func testResumeCompletesTheParkedRunAndWritesTheSignal() {
        var graph = SignalGraph()
        fluxDebugGate.apply(.pause)
        guard case let .success(.suspended(state)) = FluxBytecodeVM.runResumable(program, signals: &graph, payload: .null) else {
            XCTFail("paused run must suspend")
            return
        }
        XCTAssertNil(graph.read(5), "a parked run must not have written the signal yet")
        fluxDebugGate.apply(.resume)
        let done = FluxBytecodeVM.resume(state, signals: &graph, value: state.registers[0])
        guard case let .success(.halt(outcome)) = done else {
            XCTFail("resuming the parked run must complete it: \(String(describing: done))")
            return
        }
        XCTAssertEqual(graph.read(5), .int(7), "the resumed run applies its writes")
        XCTAssertEqual(outcome.registers[0], .int(7))
    }

    func testStepExecutesExactlyOneInstructionThenPausesAgain() {
        var graph = SignalGraph()
        fluxDebugGate.apply(.step)
        guard case let .success(.suspended(first)) = FluxBytecodeVM.runResumable(program, signals: &graph, payload: .null) else {
            XCTFail("a stepped run must suspend after one instruction")
            return
        }
        XCTAssertTrue(first.debug)
        XCTAssertEqual(Int(first.resumeOffset), 10, "exactly the LOAD_INT_CONST executed")
        XCTAssertNil(graph.read(5), "the WRITE_SIGNAL has not executed yet")
        fluxDebugGate.apply(.step)
        guard case let .success(.suspended(second)) = FluxBytecodeVM.resume(first, signals: &graph, value: first.registers[0]) else {
            XCTFail("the second step suspends before HALT")
            return
        }
        XCTAssertEqual(Int(second.resumeOffset), 15, "the WRITE_SIGNAL executed, HALT not reached")
        XCTAssertEqual(graph.read(5), .int(7))
        fluxDebugGate.apply(.resume)
        guard case .success(.halt) = FluxBytecodeVM.resume(second, signals: &graph, value: second.registers[0]) else {
            XCTFail("resume after the second step must reach HALT")
            return
        }
    }

    func testBreakpointSuspendsBeforeTheInstructionAtTheOffset() {
        var graph = SignalGraph()
        fluxDebugGate.apply(.setBreakpoint(bytecodeOffset: 10))
        guard case let .success(.suspended(state)) = FluxBytecodeVM.runResumable(program, signals: &graph, payload: .null) else {
            XCTFail("a breakpointed run must suspend at the offset")
            return
        }
        XCTAssertTrue(state.debug)
        XCTAssertEqual(Int(state.resumeOffset), 10, "the instruction AT offset 10 has not executed")
        XCTAssertNil(graph.read(5))
        // The breakpoint stays armed: the resumed run re-suspends at the same
        // offset until the debugger clears it.
        fluxDebugGate.apply(.resume)
        guard case let .success(.suspended(rehit)) = FluxBytecodeVM.resume(state, signals: &graph, value: state.registers[0]) else {
            XCTFail("the armed breakpoint suspends the resumed run too")
            return
        }
        XCTAssertEqual(Int(rehit.resumeOffset), 10)
        fluxDebugGate.apply(.clearBreakpoint(bytecodeOffset: 10))
        fluxDebugGate.apply(.resume)
        guard case .success(.halt) = FluxBytecodeVM.resume(rehit, signals: &graph, value: rehit.registers[0]) else {
            XCTFail("a cleared breakpoint must let the run reach HALT")
            return
        }
    }

    func testGateStaysInertUntilTheFirstCommandArrives() {
        // No command has been applied: the interpreter must behave exactly like
        // the oracle (the release-cost contract, ADR-0040).
        XCTAssertFalse(fluxDebugGate.enabled)
        var graph = SignalGraph()
        let result = FluxBytecodeVM.runResumable(program, signals: &graph, payload: .null)
        guard case .success(.halt) = result else {
            XCTFail("a plain run must reach HALT: \(String(describing: result))")
            return
        }
        XCTAssertFalse(fluxDebugGate.enabled, "a plain run must never arm the gate")
    }
}
