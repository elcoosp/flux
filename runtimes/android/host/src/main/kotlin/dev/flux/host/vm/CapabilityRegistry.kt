package dev.flux.host.vm

import dev.flux.host.vm.FluxValue.RecordVal
import dev.flux.host.vm.VmErrorKind.TYPE_MISMATCH

/**
 * A host capability implementation invoked by the `CALL_CAP` opcode (Appendix E §E.1),
 * unified sync/async bridge (ADR-0045).
 *
 * [call] receives the call arguments and a mutable view of the live signal store so
 * it can create a result cell. It returns the **signal id** of that result cell —
 * never the value directly:
 * - a **synchronous** method writes `Ready(value)` into the cell and returns its id;
 * - an **asynchronous** method creates the cell (state `Pending`) and returns its id
 *   immediately; the host resolves it later via [SignalStore.resolveCell], which
 *   resumes any awaiting handler.
 *
 * One signature serves both shapes; the VM never branches on sync-vs-async.
 */
public fun interface CapabilityImpl {
    /** Evaluates the capability against [args] and [signals]; returns the result-cell id. */
    public fun call(
        args: FluxValue,
        signals: SignalStore,
    ): UInt
}

/**
 * Backing state for stateful capabilities (e.g. `Storage`), shared by every
 * impl registered in a registry. Kept separate from the signal graph so
 * capabilities can hold data the reactive tree does not (a persisted blob is
 * not a UI signal).
 *
 * `CapabilityStore` is now a thin named alias over [InMemoryStorageBackend] —
 * the injection seam the registry uses. Dev/test builds register an in-memory
 * store; the app shell registers a [FileStorageBackend] so `Storage.set`/`get`/
 * `delete` persist across process restarts (Task 1, LANE-C). Both conform to
 * [StorageBackend], so the impls never know which they are talking to.
 */
public typealias CapabilityStore = InMemoryStorageBackend

/** A capability table key: `(capabilityId, methodId)`. */
public data class CapabilityKey(
    val capId: UInt,
    val methodId: UShort,
)

/**
 * The `(capId, methodId) → impl` registry injected into [FluxBytecodeVM] for
 * the `CALL_CAP` opcode (Appendix E §E.1, spec task G4).
 *
 * The MLP host replaces the previous hardcoded `if (capId == 1u && methodId ==
 * 1u)` test with a data-driven lookup: every capability — dev-mode RPC
 * forwarders and release-mode native impls alike — is registered here as a
 * `(capId, methodId)` key. An unregistered key is a `TYPE_MISMATCH` fault,
 * matching the oracle's contract that a capability must exist to be called.
 *
 * FLUX-088 slice 33: the ~20-entry dev table body lives in
 * `CapabilityRegistryDev.kt` (`devRegistryEntries`); this file is the registry
 * core — the vocabulary, the key space, lookup and the factory entry points.
 *
 * @property handlers the capability table.
 * @property store backing store for stateful capabilities.
 */
public class CapabilityRegistry(
    private val handlers: Map<CapabilityKey, CapabilityImpl>,
    private val store: StorageBackend = InMemoryStorageBackend(),
) {
    /** Looks up the impl for [capId]/[methodId], or `null` when unregistered. */
    public fun lookup(
        capId: UInt,
        methodId: UShort,
    ): CapabilityImpl? = handlers[CapabilityKey(capId, methodId)]

    /**
     * Registers FLUX-046 user-capability entries on top of this registry
     * (last-wins, mirroring [fromEntries]). This is the host half of the
     * native-module escape hatch: a user module registers its
     * [UserCapabilities-derived][dev.flux.host.vm.deriveCapabilityId]
     * `(capId, methodId)` keys here, and the compiler's user-band `CALL_CAP`
     * ids land on exactly those keys.
     */
    public fun withEntries(
        entries: Iterable<Pair<CapabilityKey, CapabilityImpl>>,
    ): CapabilityRegistry =
        fromEntries(handlers.entries.map { (key, impl) -> key to impl } + entries)

    public companion object {
        /** The oracle-faithful default table (no `Storage`/`Camera` state). */
        public fun default(): CapabilityRegistry =
            fromEntries(
                listOf(
                    CapabilityKey(1u, 1u.toUShort()) to
                        CapabilityImpl { args, signals ->
                            val arg =
                                when (val a = args) {
                                    is RecordVal ->
                                        if (a.fields.isEmpty()) {
                                            null
                                        } else {
                                            a.fields[0].value
                                        }
                                    else -> null
                                } ?: throw VmError(TYPE_MISMATCH, 0u)
                            signals.write(99u, arg)
                            99u
                        },
                ),
            )

        /**
         * Builds the MLP capability set (G4):
         * - `Camera`  (cap 1): `takePicture` (1,1), `startPreview` (1,2), `stopPreview` (1,3).
         * - `Storage` (cap 2): `setItem` (2,1), `getItem` (2,2), `removeItem` (2,3).
         * - `Router`  (cap 3): `navigate` (3,1).
         * - `Clipboard` (cap 4): `setString` (4,1), `getString` (4,2).
         * - `Geolocation` (cap 5): `getCurrentPosition` (5,1).
         * - `Push` (cap 6): `registerForNotifications` (6,1) [async], `scheduleNotification` (6,2).
         * - `Biometric` (cap 7): `authenticate` (7,1).
         * - `Background` (cap 8): `schedule` (8,1) [async], cancel (8,2).
         * - `FileSystem` (cap 9): `readAsString` (9,1), `writeAsString` (9,2), `delete` (9,3).
         * - `DeepLink` (cap 10): `openURL` (10,1).
         * - `Sensors` (cap 11): `read` (11,1).
         *
         * The table bodies live in `CapabilityRegistryDev.kt`
         * ([devRegistryEntries]); `Storage` is backed by the injected
         * [StorageBackend] (dev/test: in-memory; app shell:
         * [FileStorageBackend]) — see Task 1 (LANE-C). `Camera.take` (1,1)
         * preserves the oracle-parity echo of its first argument into signal 99
         * so `flux-vm-ref`'s `call_cap_basic` vector stays green.
         * `startPreview`/`stopPreview` manage a preview flag (signal 96) and are
         * capture no-ops in headless builds. `RouterNav.navigate` (3,1) records
         * the target string id in signal 97 (reconciler-driven).
         * `Clipboard`/`Geolocation` expose their synchronous result through
         * dedicated cells (94/93 and 92); the dev/test bodies use deterministic
         * in-memory echoes since the MLP dev host has no real pasteboard/location
         * (real OS access is a release-mode concern).
         *
         * @param backend the `Storage` persistence backend; defaults to an
         *   in-memory store (dev/test). Pass [FileStorageBackend] for a
         *   persist-to-disk registry.
         */
        public fun makeDev(
            backend: StorageBackend = InMemoryStorageBackend(),
            nativeHost: NativeCapabilityHost = DevNativeCapabilityHost(),
        ): CapabilityRegistry = fromEntries(devRegistryEntries(backend, nativeHost))

        /** The MLP dev registry: `Storage` backed by an in-memory store. */
        public val DEV: CapabilityRegistry = makeDev()

        /** An empty registry: every `CALL_CAP` faults as `TYPE_MISMATCH`. */
        public val EMPTY: CapabilityRegistry = CapabilityRegistry(emptyMap())

        /**
         * Builds a registry from [entries], keyed by `(capId, methodId)`.
         *
         * @param entries the capability bindings; duplicate keys are last-wins.
         */
        public fun fromEntries(entries: Iterable<Pair<CapabilityKey, CapabilityImpl>>): CapabilityRegistry {
            val map = LinkedHashMap<CapabilityKey, CapabilityImpl>()
            for ((key, impl) in entries) map[key] = impl
            return CapabilityRegistry(map)
        }
    }
}
