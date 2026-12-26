package dev.flux.host.vm

import dev.flux.host.signal.CellState

/**
 * Capability + await opcode family (FLUX-088 split of the former
 * `StepResult.kt` dispatch, mirroring the Rust oracle's `vm/capability.rs` +
 * `interp.rs` AWAIT bridge). Contracts: FLUX-049 permission gate ("denied
 * grant → typed error, never a crash"), ADR-0045 unified sync/async bridge.
 */

/**
 * `CALL_CAP` — resolve `(capId, methodId)` through the injected registry and
 * store the result-cell signal id in [resultReg][Instruction]. Permission gate
 * (FLUX-049): a `CALL_CAP` is only resolved when the host has granted the OS
 * permission the capability requires. An unknown capability
 * (`required_permission == null`) or a denied grant faults as
 * `CAPABILITY_DENIED` — surfaced as a red banner, never a crash into native
 * code, and never a silent no-op. Data-driven capability dispatch (G4): an
 * unregistered `(capId, methodId)` is a `TYPE_MISMATCH` fault, matching the
 * oracle's "capability must exist" contract.
 */
internal fun stepCallCap(
    instr: Instruction,
    regs: Array<FluxValue>,
    signals: SignalStore,
    capabilities: CapabilityRegistry,
    permissions: PermissionChecker,
    off: UInt,
): StepResult {
    val resultReg = instr.u8(0)
    val capId = instr.u32(1).toUInt()
    val methodId = instr.u16(5).toUShort()
    val argsReg = instr.u8(7)
    val required = requiredPermission(capId, methodId.toUInt())
    if (required == null || !permissions.isGranted(required)) {
        throw VmError(VmErrorKind.CAPABILITY_DENIED, off)
    }
    val impl = capabilities.lookup(capId, methodId)
    if (impl == null) {
        throw VmError(VmErrorKind.TYPE_MISMATCH, off)
    }
    // Unified sync/async contract (ADR-0045): the impl returns the
    // result-cell signal id; `resultReg` receives it.
    val cellId = impl.call(regs[argsReg], signals)
    regs[resultReg] = FluxValue.IntVal(cellId.toLong())
    return StepResult.Proceed
}

/**
 * `AWAIT` — unified sync/async bridge (ADR-0045): `futureReg` holds the
 * register containing the result-cell signal id returned by CALL_CAP. Park
 * only while the cell is `Pending`; a `Ready` cell continues with its value in
 * `r0` (one re-entry, no real park); an `Error` cell faults the handler.
 */
internal fun stepAwait(
    instr: Instruction,
    regs: Array<FluxValue>,
    signals: SignalStore,
    nextIndex: Int,
    off: UInt,
): StepResult {
    val futureReg = instr.u8(1).toInt()
    val cellId =
        when (val r = regs[futureReg]) {
            is FluxValue.IntVal -> r.value.toUInt()
            else -> throw VmError(VmErrorKind.TYPE_MISMATCH, off)
        }
    return when (signals.cellState(cellId)) {
        CellState.Ready -> {
            regs[0] = signals.read(cellId) ?: FluxValue.NullVal
            StepResult.Proceed
        }
        CellState.Pending -> StepResult.Suspend(nextIndex, futureReg)
        CellState.Error -> throw VmError(VmErrorKind.TYPE_MISMATCH, off)
    }
}
