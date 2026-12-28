package dev.flux.host

import dev.flux.host.ReactiveDispatcher
import dev.flux.host.shadow.ShadowTree
import dev.flux.host.shadow.applyFrame
import dev.flux.host.shadow.reconcileDirty
import dev.flux.host.signal.SignalGraph
import dev.flux.host.transport.MockTransport
import dev.flux.host.vm.CapabilityImpl
import dev.flux.host.vm.CapabilityKey
import dev.flux.host.vm.CapabilityRegistry
import dev.flux.host.vm.FileStorageBackend
import dev.flux.host.vm.FluxBytecodeVM
import dev.flux.host.vm.FluxValue
import dev.flux.host.vm.InMemorySignals
import dev.flux.host.vm.InMemoryStorageBackend
import dev.flux.host.vm.HttpRequestStore
import dev.flux.host.vm.HttpTransport
import dev.flux.host.vm.TableStringResolver
import dev.flux.host.vm.makeHttpResolver
import dev.flux.host.vm.httpPersistEntries
import dev.flux.host.vm.SignalStore
import dev.flux.host.signal.CellState
import dev.flux.host.vm.PermissionChecker
import dev.flux.host.vm.VmErrorKind
import dev.flux.host.vm.VmResult
import dev.flux.host.wire.ClosureRef
import dev.flux.host.wire.FrameBuilder
import dev.flux.host.wire.FrameDeserializer
import dev.flux.host.wire.WireValue
import dev.flux.ui.PropsIndex
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.runTest
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Test

/**
 * Spec-gap fixes for the Android runtime (P2 / FLUX-00X): G1 handler transport,
 * G2 memory cap, G3 real string ops, G4 CALL_CAP registry, G5 lifecycle hooks,
 * G6 `@pure` reconciliation skip. One RED-then-GREEN test per gap.
 *
 * These pin the behaviors the production runtime must guarantee so a
 * regression is caught without re-running the full conformance suite.
 */
class RuntimeFixesTest {
    private val stdlibKinds = listOf("column", "text", "button", "row", "textinput", "screen", "router")
    private val stdlibEntries =
        (100u..106u).zip(stdlibKinds) +
            listOf(200u to "text", 300u to "button", 500u to "screen", 600u to "router")

    // ── G1: decode + register handlers (Gap G1, critical) ────────────────────

    @Test
    fun `init frame with handler registers and runs on dispatch`() =
        runTest {
            val dispatcher = StandardTestDispatcher(testScheduler)
            val scope = TestScope(dispatcher)
            val signals = SignalGraph()
            signals.seed(listOf(1u to FluxValue.NullVal))

            // Handler 5 writes signal 1 = 1 (READ_SIGNAL r0,1; LOAD_INT_CONST r1,1;
            // ADD_I64 r0,r0,r1; WRITE_SIGNAL 1,r0; HALT).
            val handlerBytecode = counterSetClosure()
            val blob = handlerBytecode
            val handlerId = 5u
            val closureRef =
                ClosureRef(
                    hash = ByteArray(8),
                    bytecodeOffset = 0u,
                    bytecodeLen = handlerBytecode.size.toUShort(),
                    signals = emptyList(),
                    span = null,
                    excerpt = null,
                )

            val bytes =
                FrameBuilder()
                    .apply {
                        magic()
                        version(1)
                        seq(0)
                        flags(fullTree = true, hasPure = false)
                        patchCount(0)
                        handlerCount(1)
                        stringCount(stdlibEntries.size)
                        handlerSection(blob, listOf(handlerId to closureRef))
                        for ((id, kind) in stdlibEntries) stringEntry(id, kind)
                        node(id = 1u, kind = 0x12u, component = 100u, props = emptyList(), childIds = listOf(2u))
                        node(id = 2u, kind = 0x10u, component = 200u, props = emptyList(), childIds = emptyList())
                    }.build()

            val frame = FrameDeserializer.deserialize(bytes)
            assertEquals(1, frame.handlers.size)
            assertEquals(handlerId, frame.handlers[0].handlerId)

            val tree = ShadowTree(AdapterRegistry.fromStringTable(stdlibEntries.map { (id, k) -> StringTableEntry(id, k) }))
            val transport = MockTransport()
            val executor = FluxExecutor(tree, signals, transport, vmScope = scope, reactiveDispatcher = ReactiveDispatcher.test(dispatcher))
            executor.onError = { throw AssertionError("executor error: $it") }
            // The real integration path: receiveFrame deserializes, registers
            // handlers into the VM, and applies the tree.
            executor.receiveFrame(bytes)
            dispatcher.scheduler.runCurrent()

            // Handler must now be registered and dispatchable.
            executor.dispatch(handlerId)
            signals.flush()
            assertEquals(FluxValue.IntVal(1), signals.read(1u))
        }

    // ── G2: 16 MiB memory cap ────────────────────────────────────────────────

    @Test
    fun `small allocation succeeds`() {
        // One ALLOC_LIST with cap 10 → 80 bytes, well under the cap.
        val prog =
            byteArrayOf(
                0x80.toByte(), // ALLOC_LIST r0, cap=10
                0,
                10,
                0,
                0x00, // HALT
            )
        val out = FluxBytecodeVM.run(prog, InMemorySignals(), FluxValue.NullVal)
        assertTrue(out is VmResult.Success, "small allocation should succeed: $out")
    }

    @Test
    fun `self-push doubling fails with MemoryExhausted inside the gas budget`() {
        // ADR-0060 (roadmap §2.0.6): `LIST_PUSH r0, r0` doubles the list's deep
        // size per instruction — 8 * (2^21 - 1) bytes charged at the 21st push
        // crosses the 16_000_000 pool, far inside the 100k gas budget. The
        // dispatch_cap fuzz target reached gigabytes of RSS before the pool
        // existed. Mirrors the `memory_pool_self_push_doubling` ISA vector.
        val prog =
            byteArrayOf(
                0x80.toByte(), 0, 0, 0, // ALLOC_LIST r0, cap=0
            ) +
                ByteArray(24 * 3) { i ->
                    when (i % 3) {
                        0 -> 0x81.toByte() // LIST_PUSH r0, r0
                        else -> 0
                    }
                } +
                byteArrayOf(0x00) // HALT (unreached)
        val out = FluxBytecodeVM.run(prog, InMemorySignals(), FluxValue.NullVal)
        assertTrue(out is VmResult.Failure, "doubling pushes must fault: $out")
        out as VmResult.Failure
        assertEquals(VmErrorKind.MEMORY_EXHAUSTED, out.kind)
    }

    @Test
    fun `allocation past 16 MiB fails with MemoryExhausted`() {
        // 40 ALLOC_LIST(r0, cap=65535): each adds 65535*8 = 524280 bytes.
        // 31st crosses 16_000_000 → MEMORY_EXHAUSTED.
        val prog = ByteArray(40 * 4 + 1)
        for (i in 0 until 40) {
            val base = i * 4
            prog[base] = 0x80.toByte() // ALLOC_LIST
            prog[base + 1] = 0 // dst r0
            prog[base + 2] = 0xFF.toByte() // cap lo
            prog[base + 3] = 0xFF.toByte() // cap hi (u16 = 65535)
        }
        prog[40 * 4] = 0x00 // HALT (unreached)
        val out = FluxBytecodeVM.run(prog, InMemorySignals(), FluxValue.NullVal)
        assertTrue(out is VmResult.Failure, "over-cap allocation must fault: $out")
        out as VmResult.Failure
        assertEquals(VmErrorKind.MEMORY_EXHAUSTED, out.kind)
    }

    // ── G3: real STR_LEN / STR_CONCAT ────────────────────────────────────────

    @Test
    fun `STR_LEN resolves real string length`() {
        // LOAD_STR_CONST r0, 7 ; STR_LEN r1, r0 ; HALT  (string 7 = "hello").
        val prog =
            byteArrayOf(
                0xB3.toByte(),
                0,
                7,
                0,
                0,
                0, // LOAD_STR_CONST r0, 7
                0x53.toByte(),
                1,
                0,
                0, // STR_LEN r1, r0
                0x00,
            )
        val resolver = TableStringResolver(mapOf(7u to "hello"))
        val out = FluxBytecodeVM.run(prog, InMemorySignals(), FluxValue.NullVal, resolver)
        assertTrue(out is VmResult.Success, "str_len should succeed: $out")
        out as VmResult.Success
        assertEquals(FluxValue.IntVal(5), out.outcome.registers[1])
    }

    @Test
    fun `STR_CONCAT joins real strings then STR_LEN observes length`() {
        // r0=7("hello"), r1=8("world"), r2=concat, r3=len(r2) → 10.
        val prog =
            byteArrayOf(
                0xB3.toByte(),
                0,
                7,
                0,
                0,
                0, // LOAD_STR_CONST r0, 7
                0xB3.toByte(),
                1,
                8,
                0,
                0,
                0, // LOAD_STR_CONST r1, 8
                0x50.toByte(),
                2,
                0,
                1, // STR_CONCAT r2, r0, r1
                0x53.toByte(),
                3,
                2,
                0, // STR_LEN r3, r2
                0x00,
            )
        val resolver = TableStringResolver(mapOf(7u to "hello", 8u to "world"))
        val out = FluxBytecodeVM.run(prog, InMemorySignals(), FluxValue.NullVal, resolver)
        assertTrue(out is VmResult.Success, "str_concat should succeed: $out")
        out as VmResult.Success
        assertEquals(FluxValue.IntVal(10), out.outcome.registers[3])
    }

    // ── G4: CALL_CAP registry (data-driven) ─────────────────────────────────

    @Test
    fun `CALL_CAP routes a non default cap id through the registry`() {
        // CALL_CAP r0, cap=2, method=5, args=r1 ; HALT. Registry returns 42.
        val prog =
            byteArrayOf(
                0x90.toByte(), // CALL_CAP
                0, // result reg r0
                2,
                0,
                0,
                0, // capId = 2
                5,
                0, // methodId = 5
                1, // args reg r1
                0x00,
            )
        val registry =
            CapabilityRegistry.fromEntries(
                listOf(
                    CapabilityKey(2u, 5u.toUShort()) to
                        CapabilityImpl { _args, signals ->
                            signals.write(42u, FluxValue.IntVal(42))
                            42u
                        },
                ),
            )
        val out = FluxBytecodeVM.run(prog, InMemorySignals(), FluxValue.NullVal, capabilities = registry)
        assertTrue(out is VmResult.Success, "registered cap should succeed: $out")
        out as VmResult.Success
        assertEquals(FluxValue.IntVal(42), out.outcome.registers[0])
    }

    @Test
    fun `CALL_CAP with no registry entry faults`() {
        val prog =
            byteArrayOf(
                0x90.toByte(),
                0,
                2,
                0,
                0,
                0, // capId = 2 (unregistered)
                5,
                0,
                1,
                0x00,
            )
        // Empty registry → unknown cap faults as TYPE_MISMATCH.
        val out = FluxBytecodeVM.run(prog, InMemorySignals(), FluxValue.NullVal, capabilities = CapabilityRegistry.EMPTY)
        assertTrue(out is VmResult.Failure, "unregistered cap must fault: $out")
        out as VmResult.Failure
        assertEquals(VmErrorKind.TYPE_MISMATCH, out.kind)
    }

    // ── G4: real MLP capability surface (ADR-0045) ──────────────────────────

    @Test
    fun `Storage set then get round-trips through DEV registry`() {
        val registry = CapabilityRegistry.DEV
        val signals = InMemorySignals()
        val setArgs =
            FluxValue.RecordVal(
                listOf(
                    FluxValue.Field(0u.toUShort(), FluxValue.StrVal(7u)),
                    FluxValue.Field(1u.toUShort(), FluxValue.ListVal(listOf(FluxValue.IntVal(1), FluxValue.IntVal(2)))),
                ),
            )
        val setOut = registry.lookup(2u, 1u.toUShort())!!.call(setArgs, signals)
        // ADR-0045: `call` returns the result-cell signal id (Storage.set exposes the
        // value via signal 95), not the value itself.
        assertEquals(95u, setOut, "Storage.set returns its result-cell id")
        val getArgs = FluxValue.RecordVal(listOf(FluxValue.Field(0u.toUShort(), FluxValue.StrVal(7u))))
        val getOut = registry.lookup(2u, 2u.toUShort())!!.call(getArgs, signals)
        assertEquals(95u, getOut, "Storage.get returns its result-cell id")
        assertEquals(
            FluxValue.ListVal(listOf(FluxValue.IntVal(1), FluxValue.IntVal(2))),
            signals.read(95u),
            "Storage.get returns persisted value",
        )
    }

    @Test
    fun `Router navigate records target in signal 97`() {
        val registry = CapabilityRegistry.DEV
        val signals = InMemorySignals()
        val out = registry.lookup(3u, 1u.toUShort())!!.call(FluxValue.StrVal(42u), signals)
        // ADR-0045: `call` returns the result-cell signal id (RouterNav.navigate records the
        // target in signal 97), not `NullVal`.
        assertEquals(97u, out, "RouterNav.navigate returns its result-cell id")
        assertEquals(FluxValue.StrVal(42u), signals.read(97u), "RouterNav.navigate records target in signal 97")
    }

    @Test
    fun `Camera take echoes for oracle parity`() {
        val registry = CapabilityRegistry.DEV
        val signals = InMemorySignals()
        val out =
            registry
                .lookup(
                    1u,
                    1u.toUShort(),
                )!!
                .call(FluxValue.RecordVal(listOf(FluxValue.Field(0u.toUShort(), FluxValue.IntVal(7)))), signals)
        // ADR-0045: `call` returns the result-cell signal id (Camera.take echoes arg into signal 99), not the value.
        assertEquals(99u, out, "Camera.take returns its result-cell id")
        assertEquals(FluxValue.IntVal(7), signals.read(99u), "Camera.take echoes into signal 99")
    }

    @Test
    fun `Storage delete clears value`() {
        val registry = CapabilityRegistry.DEV
        val signals = InMemorySignals()
        val key = FluxValue.RecordVal(listOf(FluxValue.Field(0u.toUShort(), FluxValue.StrVal(11u))))
        val value =
            FluxValue.RecordVal(
                listOf(
                    FluxValue.Field(0u.toUShort(), FluxValue.StrVal(11u)),
                    FluxValue.Field(1u.toUShort(), FluxValue.ListVal(listOf(FluxValue.IntVal(9)))),
                ),
            )
        registry.lookup(2u, 1u.toUShort())!!.call(value, signals)
        assertEquals(FluxValue.ListVal(listOf(FluxValue.IntVal(9))), signals.read(95u), "present before delete")
        registry.lookup(2u, 3u.toUShort())!!.call(key, signals)
        assertEquals(FluxValue.NullVal, signals.read(95u), "cleared after delete")
    }

    // ── LANE-C Task 1: `Storage` must persist across registry instances ──────

    @Test
    fun `Storage set persists across registry recreation using a file backend`() {
        val dir = java.nio.file.Files.createTempDirectory("flux-lane-c-storage").toFile().also { it.deleteOnExit() }
        val key = FluxValue.RecordVal(listOf(FluxValue.Field(0u.toUShort(), FluxValue.StrVal(7u))))
        val value =
            FluxValue.RecordVal(
                listOf(
                    FluxValue.Field(0u.toUShort(), FluxValue.StrVal(7u)),
                    FluxValue.Field(1u.toUShort(), FluxValue.ListVal(listOf(FluxValue.IntVal(1), FluxValue.IntVal(2)))),
                ),
            )

        // Write via the first registry (file-backed).
        val first = CapabilityRegistry.makeDev(backend = FileStorageBackend(dir))
        val firstSignals = InMemorySignals()
        assertEquals(95u, first.lookup(2u, 1u.toUShort())!!.call(value, firstSignals))

        // Drop the registry instance; only the on-disk dir survives. A second
        // registry over the same dir must observe the persisted value (real
        // persistence, not an in-memory cache).
        val second = CapabilityRegistry.makeDev(backend = FileStorageBackend(dir))
        val secondSignals = InMemorySignals()
        val gotCell = second.lookup(2u, 2u.toUShort())!!.call(key, secondSignals)
        assertEquals(95u, gotCell, "Storage.get returns its result-cell id after recreation")
        assertEquals(
            FluxValue.ListVal(listOf(FluxValue.IntVal(1), FluxValue.IntVal(2))),
            secondSignals.read(95u),
            "Storage value must survive registry recreation (real persistence)",
        )

        // Delete via the recreated registry; a fresh read must be null on disk.
        second.lookup(2u, 3u.toUShort())!!.call(key, secondSignals)
        val third = CapabilityRegistry.makeDev(backend = FileStorageBackend(dir))
        val thirdSignals = InMemorySignals()
        third.lookup(2u, 2u.toUShort())!!.call(key, thirdSignals)
        assertEquals(FluxValue.NullVal, thirdSignals.read(95u), "Storage.delete must clear the persisted value")
    }

    // ── LANE-C Task 3: new capabilities (Clipboard / Geolocation) ─────────────

    @Test
    fun `Clipboard set then get round-trips through DEV registry`() {
        val registry = CapabilityRegistry.DEV
        val signals = InMemorySignals()
        // Clipboard.set(value=Str(7)) (4,1) → cell id 94.
        val setCell = registry.lookup(4u, 1u.toUShort())!!.call(FluxValue.StrVal(7u), signals)
        assertEquals(94u, setCell, "Clipboard.set returns its result-cell id")
        // Clipboard.get() (4,2) exposes the value through cell 93.
        val getCell = registry.lookup(4u, 2u.toUShort())!!.call(FluxValue.NullVal, signals)
        assertEquals(93u, getCell, "Clipboard.get returns its result-cell id")
        assertEquals(FluxValue.StrVal(7u), signals.read(93u), "Clipboard.get returns the value set earlier")
    }

    @Test
    fun `Clipboard get defaults to null when nothing set`() {
        val registry = CapabilityRegistry.DEV
        val signals = InMemorySignals()
        val getCell = registry.lookup(4u, 2u.toUShort())!!.call(FluxValue.NullVal, signals)
        assertEquals(93u, getCell, "Clipboard.get returns its result-cell id")
        assertEquals(FluxValue.NullVal, signals.read(93u), "Clipboard.get defaults to null when nothing set")
    }

    @Test
    fun `Geolocation get returns null on the dev host`() {
        val registry = CapabilityRegistry.DEV
        val signals = InMemorySignals()
        // Geolocation.get() (5,1): the MLP dev host has no real location provider,
        // so it surfaces a deterministic `null` (no fix) through cell 92.
        val getCell = registry.lookup(5u, 1u.toUShort())!!.call(FluxValue.NullVal, signals)
        assertEquals(92u, getCell, "Geolocation.get returns its result-cell id")
        assertEquals(FluxValue.NullVal, signals.read(92u), "Geolocation.get is null on the dev host")
    }

    // ── FLUX-047: Http (cap 14) + Persist (cap 15) host bodies ──────────────

    @Test
    fun `Persist put then get round-trips through the DEV registry`() {
        val registry = CapabilityRegistry.DEV
        val signals = InMemorySignals()
        val key = FluxValue.StrVal(7u)
        val value = FluxValue.ListVal(listOf(FluxValue.IntVal(1), FluxValue.IntVal(2)))
        val putCell = registry.lookup(15u, 1u.toUShort())!!.call(
            FluxValue.RecordVal(listOf(FluxValue.Field(0u.toUShort(), key), FluxValue.Field(1u.toUShort(), value))),
            signals,
        )
        // Persist.put allocates a fresh cell carrying the stored value.
        val putValue = signals.read(putCell)
        assertTrue(putValue is FluxValue.ListVal, "Persist.put returns the stored value")
        // Persist.get reads it back through a new cell.
        val getCell = registry.lookup(15u, 2u.toUShort())!!.call(FluxValue.RecordVal(listOf(FluxValue.Field(0u.toUShort(), key))), signals)
        assertEquals(value, signals.read(getCell), "Persist.get returns the value put earlier")
    }

    @Test
    fun `Persist query enumerates every stored entry`() {
        val backend = InMemoryStorageBackend()
        val registry = CapabilityRegistry.makeDev(backend = backend)
        val signals = InMemorySignals()
        val valueA = FluxValue.IntVal(11)
        val valueB = FluxValue.IntVal(22)
        registry.lookup(15u, 1u.toUShort())!!.call(
            FluxValue.RecordVal(listOf(FluxValue.Field(0u.toUShort(), FluxValue.StrVal(100u)), FluxValue.Field(1u.toUShort(), valueA))),
            signals,
        )
        registry.lookup(15u, 1u.toUShort())!!.call(
            FluxValue.RecordVal(listOf(FluxValue.Field(0u.toUShort(), FluxValue.StrVal(200u)), FluxValue.Field(1u.toUShort(), valueB))),
            signals,
        )
        val queryCell = registry.lookup(15u, 3u.toUShort())!!.call(FluxValue.NullVal, signals)
        val listed = signals.read(queryCell)
        assertTrue(listed is FluxValue.ListVal, "Persist.query returns a list")
        assertEquals(2, (listed as FluxValue.ListVal).items.size, "Persist.query lists both stored entries")
    }

    @Test
    fun `Persist delete clears the stored value`() {
        val registry = CapabilityRegistry.DEV
        val signals = InMemorySignals()
        val key = FluxValue.StrVal(7u)
        registry.lookup(15u, 1u.toUShort())!!.call(
            FluxValue.RecordVal(listOf(FluxValue.Field(0u.toUShort(), key), FluxValue.Field(1u.toUShort(), FluxValue.IntVal(99)))),
            signals,
        )
        registry.lookup(15u, 4u.toUShort())!!.call(FluxValue.RecordVal(listOf(FluxValue.Field(0u.toUShort(), key))), signals)
        val getCell = registry.lookup(15u, 2u.toUShort())!!.call(FluxValue.RecordVal(listOf(FluxValue.Field(0u.toUShort(), key))), signals)
        assertEquals(FluxValue.NullVal, signals.read(getCell), "Persist.get is null after Persist.delete")
    }

    @Test
    fun `Http fetch returns a pending cell stashed for the resolver`() {
        val registry = CapabilityRegistry.DEV
        val signals = InMemorySignals()
        // Http.fetch(url) (14,1): allocates a Pending cell and records the GET.
        val cell = registry.lookup(14u, 1u.toUShort())!!.call(
            FluxValue.RecordVal(listOf(FluxValue.Field(0u.toUShort(), FluxValue.StrVal(42u)))),
            signals,
        )
        assertEquals(1_000_001u, cell, "Http.fetch allocates a fresh result-cell id")
        assertEquals(CellState.Pending, signals.cellState(cell), "Http.fetch parks the cell as Pending")
    }

    @Test
    fun `Http getJson parks a pending cell that the resolver settles to JSON`() = runTest {
        val sharedStore = HttpRequestStore()
        val url = "http://example.test/data.json"
        val transport = object : HttpTransport {
            override fun request(method: String, url: String, body: String?): String = """{"ok":true,"n":3}"""
        }
        val backend = InMemoryStorageBackend()
        // Build the registry with the SAME request store the resolver reads from.
        val registry = CapabilityRegistry.fromEntries(httpPersistEntries(sharedStore, transport, backend))
        val signals = InMemorySignals()
        val resolver = makeHttpResolver(sharedStore, transport, TableStringResolver(mapOf(42u to url)))
        val cell = registry.lookup(14u, 2u.toUShort())!!.call(
            FluxValue.RecordVal(listOf(FluxValue.Field(0u.toUShort(), FluxValue.StrVal(42u)))),
            signals,
        )
        assertEquals(CellState.Pending, signals.cellState(cell))
        val settled = resolver.resolve(FluxValue.IntVal(cell.toLong()))
        assertTrue(settled is FluxValue.RecordVal, "Http.getJson response parses to a RecordVal")
        signals.resolveCell(cell, settled)
        assertEquals(settled, signals.read(cell), "Resolved JSON reaches the awaiter")
    }

    // ── G5: lifecycle hooks ──────────────────────────────────────────────────

    @Test
    fun `onMount runs on node creation and mutates state`() =
        runTest {
            val dispatcher = StandardTestDispatcher(testScheduler)
            val scope = TestScope(dispatcher)
            val signals = SignalGraph()

            // onMount for node 2 writes signal 99 = 7.
            val onMount = closureWriteSignal(99u, 7)
            val bytes =
                FrameBuilder()
                    .apply {
                        magic()
                        version(1)
                        seq(0)
                        flags(fullTree = true)
                        patchCount(0)
                        handlerCount(0)
                        stringCount(stdlibEntries.size)
                        for ((id, kind) in stdlibEntries) stringEntry(id, kind)
                        node(id = 1u, kind = 0x12u, component = 100u, props = emptyList(), childIds = listOf(2u))
                        node(id = 2u, kind = 0x10u, component = 200u, props = emptyList(), childIds = emptyList())
                    }.build()

            val frame = FrameDeserializer.deserialize(bytes)
            val tree = ShadowTree(AdapterRegistry.fromStringTable(stdlibEntries.map { (id, k) -> StringTableEntry(id, k) }))
            val transport = MockTransport()
            val executor = FluxExecutor(tree, signals, transport, vmScope = scope, reactiveDispatcher = ReactiveDispatcher.test(dispatcher))
            executor.onError = { throw AssertionError("g5 onMount error: $it") }
            executor.registerLifecycle(2u, FluxExecutor.LifecycleHooks(onMount = onMount))
            tree.applyFrame(frame, executor)
            dispatcher.scheduler.runCurrent()
            signals.flush()
            assertEquals(FluxValue.IntVal(7), signals.read(99u))
        }

    @Test
    fun `onCleanup runs on remove patch`() =
        runTest {
            val dispatcher = StandardTestDispatcher(testScheduler)
            val scope = TestScope(dispatcher)
            val signals = SignalGraph()

            val onCleanup = closureWriteSignal(98u, 1)
            val initBytes =
                FrameBuilder()
                    .apply {
                        magic()
                        version(1)
                        seq(0)
                        flags(fullTree = true)
                        patchCount(0)
                        handlerCount(0)
                        stringCount(stdlibEntries.size)
                        for ((id, kind) in stdlibEntries) stringEntry(id, kind)
                        node(id = 1u, kind = 0x12u, component = 100u, props = emptyList(), childIds = listOf(2u))
                        node(id = 2u, kind = 0x10u, component = 200u, props = emptyList(), childIds = emptyList())
                    }.build()
            val frame = FrameDeserializer.deserialize(initBytes)
            val tree = ShadowTree(AdapterRegistry.fromStringTable(stdlibEntries.map { (id, k) -> StringTableEntry(id, k) }))
            val transport = MockTransport()
            val executor = FluxExecutor(tree, signals, transport, vmScope = scope, reactiveDispatcher = ReactiveDispatcher.test(dispatcher))
            executor.onError = { throw AssertionError("g5 onCleanup error: $it") }
            executor.registerLifecycle(2u, FluxExecutor.LifecycleHooks(onCleanup = onCleanup))
            tree.applyFrame(frame, executor)
            dispatcher.scheduler.runCurrent()

            // Remove node 2 → onCleanup fires.
            val remove =
                FrameBuilder()
                    .apply {
                        magic()
                        version(1)
                        seq(1)
                        flags(fullTree = false)
                        patchCount(1)
                        handlerCount(0)
                        stringCount(0)
                        patchRemove(2u)
                    }.build()
            tree.applyFrame(FrameDeserializer.deserialize(remove), executor)
            dispatcher.scheduler.runCurrent()
            signals.flush()
            assertEquals(FluxValue.IntVal(1), signals.read(98u))
        }

    // ── G6: @pure subtree skip ──────────────────────────────────────────────

    @Test
    fun `pure node with unchanged props is not re reconciled on unrelated update`() =
        runTest {
            val dispatcher = StandardTestDispatcher(testScheduler)
            val scope = TestScope(dispatcher)
            val signals = SignalGraph()
            val bytes =
                FrameBuilder()
                    .apply {
                        magic()
                        version(1)
                        seq(0)
                        flags(fullTree = true, hasPure = true)
                        patchCount(0)
                        handlerCount(0)
                        stringCount(stdlibEntries.size)
                        for ((id, kind) in stdlibEntries) stringEntry(id, kind)
                        // root column (id=1) with a pure text child (id=2) and a sibling (id=3).
                        node(id = 1u, kind = 0x12u, component = 100u, props = emptyList(), childIds = listOf(2u, 3u))
                        node(
                            id = 2u,
                            kind = 0x10u,
                            component = 200u,
                            props = listOf(PropsIndex.TEXT_TEXT to WireValue.StrVal(7u)),
                            childIds = emptyList(),
                            pure = true,
                        )
                        node(
                            id = 3u,
                            kind = 0x10u,
                            component = 200u,
                            props = listOf(PropsIndex.TEXT_TEXT to WireValue.StrVal(8u)),
                            childIds = emptyList(),
                        )
                    }.build()
            val frame = FrameDeserializer.deserialize(bytes)
            assertEquals(true, frame.extraNodes.first { it.id == 2u }.isPure)

            val tree = ShadowTree(AdapterRegistry.fromStringTable(stdlibEntries.map { (id, k) -> StringTableEntry(id, k) }))
            val transport = MockTransport()
            val executor = FluxExecutor(tree, signals, transport, vmScope = scope, reactiveDispatcher = ReactiveDispatcher.test(dispatcher))
            tree.applyFrame(frame, executor)
            assertEquals(1, tree.reconcileCount(2u))
            assertEquals(1, tree.reconcileCount(3u))

            // Update the sibling (id=3) only — the pure node 2 must NOT reconcile again.
            val update =
                FrameBuilder()
                    .apply {
                        magic()
                        version(1)
                        seq(1)
                        flags(fullTree = false)
                        patchCount(1)
                        handlerCount(0)
                        stringCount(0)
                        patchUpdate(id = 3u, changes = listOf(PropsIndex.TEXT_TEXT to WireValue.StrVal(77u)))
                    }.build()
            tree.applyFrame(FrameDeserializer.deserialize(update), executor)
            assertEquals(1, tree.reconcileCount(2u), "@pure node must not re-reconcile on unrelated update")
            assertEquals(2, tree.reconcileCount(3u), "sibling should reconcile")
        }

    @Test
    fun `pure node with identical props update is skipped`() =
        runTest {
            val dispatcher = StandardTestDispatcher(testScheduler)
            val scope = TestScope(dispatcher)
            val signals = SignalGraph()
            val bytes =
                FrameBuilder()
                    .apply {
                        magic()
                        version(1)
                        seq(0)
                        flags(fullTree = true, hasPure = true)
                        patchCount(0)
                        handlerCount(0)
                        stringCount(stdlibEntries.size)
                        for ((id, kind) in stdlibEntries) stringEntry(id, kind)
                        node(id = 1u, kind = 0x12u, component = 100u, props = emptyList(), childIds = listOf(2u))
                        node(
                            id = 2u,
                            kind = 0x10u,
                            component = 200u,
                            props = listOf(PropsIndex.TEXT_TEXT to WireValue.StrVal(7u)),
                            childIds = emptyList(),
                            pure = true,
                        )
                    }.build()
            val frame = FrameDeserializer.deserialize(bytes)
            val tree = ShadowTree(AdapterRegistry.fromStringTable(stdlibEntries.map { (id, k) -> StringTableEntry(id, k) }))
            val transport = MockTransport()
            val executor = FluxExecutor(tree, signals, transport, vmScope = scope, reactiveDispatcher = ReactiveDispatcher.test(dispatcher))
            tree.applyFrame(frame, executor)
            assertEquals(1, tree.reconcileCount(2u))

            // Re-send the SAME props for the pure node → skip.
            val update =
                FrameBuilder()
                    .apply {
                        magic()
                        version(1)
                        seq(1)
                        flags(fullTree = false)
                        patchCount(1)
                        handlerCount(0)
                        stringCount(0)
                        patchUpdate(id = 2u, changes = listOf(PropsIndex.TEXT_TEXT to WireValue.StrVal(7u)))
                    }.build()
            tree.applyFrame(FrameDeserializer.deserialize(update), executor)
            assertEquals(1, tree.reconcileCount(2u), "@pure node with identical props must skip reconcile")
        }

    // ── bytecode helpers ─────────────────────────────────────────────────────

    /** Writes [value] into signal [id], then halts (LOAD_INT_CONST r0,value ; WRITE_SIGNAL id,r0 ; HALT). */
    private fun closureWriteSignal(
        id: UInt,
        value: Long,
    ): ByteArray =
        byteArrayOf(
            0xB0.toByte(),
            0,
            value.toInt().toByte(),
            0,
            0,
            0,
            0,
            0,
            0,
            0, // LOAD_INT_CONST r0, value
            0x11.toByte(),
            id.toInt().toByte(),
            0,
            0,
            0,
            0, // WRITE_SIGNAL id, r0
            0x00, // HALT
        )

    /** Writes signal 1 = 1 directly (LOAD_INT_CONST r0,1 ; WRITE_SIGNAL 1,r0 ; HALT). */
    private fun counterSetClosure(): ByteArray =
        byteArrayOf(
            0xB0.toByte(),
            0,
            1,
            0,
            0,
            0,
            0,
            0,
            0,
            0, // LOAD_INT_CONST r0, 1
            0x11.toByte(),
            1,
            0,
            0,
            0,
            0, // WRITE_SIGNAL 1, r0
            0x00, // HALT
        )

// ── G7: RouterNav.navigate signal (97) swaps the visible Screen ───────────────

@Test
fun `router navigates to the screen matching signal 97`() =
    runTest {
        val dispatcher = StandardTestDispatcher(testScheduler)
        val scope = TestScope(dispatcher)
        val signals = SignalGraph()
        signals.seed(emptyList())

        // `route` prop index is FNV-1a("route"); the wire interns the literal.
        val routeProp = fnv1aRoutePropIndex()
        val homeId = 10u
        val settingsId = 11u

        val bytes =
            FrameBuilder()
                .apply {
                    magic()
                    version(1)
                    seq(0)
                    flags(fullTree = true, hasPure = false)
                    patchCount(0)
                    handlerCount(0)
                    stringCount(stdlibEntries.size + 2)
                    for ((id, kind) in stdlibEntries) stringEntry(id, kind)
                    stringEntry(homeId, "home")
                    stringEntry(settingsId, "settings")
                    // Root Router (component 600) with two Screen children.
                    node(
                        id = 1u,
                        kind = 0x12u,
                        component = 600u,
                        props = emptyList(),
                        childIds = listOf(2u, 3u),
                    )
                    node(
                        id = 2u,
                        kind = 0x12u,
                        component = 500u,
                        props = listOf(routeProp to WireValue.StrVal(homeId)),
                        childIds = emptyList(),
                    )
                    node(
                        id = 3u,
                        kind = 0x12u,
                        component = 500u,
                        props = listOf(routeProp to WireValue.StrVal(settingsId)),
                        childIds = emptyList(),
                    )
                }.build()

        val tree = ShadowTree(AdapterRegistry.fromStringTable(stdlibEntries.map { (id, k) -> StringTableEntry(id, k) }))
        val transport = MockTransport()
        val executor =
            FluxExecutor(tree, signals, transport, vmScope = scope, reactiveDispatcher = ReactiveDispatcher.test(dispatcher))
        executor.onError = { throw AssertionError("executor error: $it") }
        executor.receiveFrame(bytes)
        dispatcher.scheduler.runCurrent()

        // With signal 97 unset, the router shows its first screen (home, id 2).
        val routerView = tree.rootNode?.view ?: error("router root not built")
        assertEquals(1, routerView.children().size, "router should show exactly one screen")
        assertEquals(2u, routerView.children().first().nodeId, "default visible screen should be home")

        // RouterNav.navigate("settings") writes the route record to signal 97.
        signals.write(
            97u,
            FluxValue.RecordVal(listOf(FluxValue.Field(0u, FluxValue.StrVal(settingsId)))),
        )
        signals.flush()
        tree.reconcileDirty(tree.rootNode?.id ?: 0u, setOf(97u))

        // The router must now show only the settings screen (id 3).
        assertEquals(1, routerView.children().size, "router should show exactly one screen after navigation")
        assertEquals(3u, routerView.children().first().nodeId, "visible screen should have swapped to settings")
    }

/**
 * Pins the exact query the Android Compose renderer ([dev.flux.app.ShadowTreeRenderer])
 * now depends on: `ShadowTree.activeChildOf` must return the *settings* screen
 * once signal 97 carries the settings route. Without this, the renderer would
 * stack every screen in a column and `RouterNav.navigate` would do nothing on
 * device (the reported "navigation does nothing" bug). Mirrors the host-side G7
 * assertion but at the renderer-consumed API.
 */
@Test
fun `activeChildOf returns the settings screen once signal 97 is set`() =
    runTest {
        val dispatcher = StandardTestDispatcher(testScheduler)
        val scope = TestScope(dispatcher)
        val signals = SignalGraph()
        val routeProp = fnv1aRoutePropIndex()
        val homeId = 10u
        val settingsId = 11u

        val bytes =
            FrameBuilder()
                .apply {
                    magic()
                    version(1)
                    seq(0)
                    flags(fullTree = true, hasPure = false)
                    patchCount(0)
                    handlerCount(0)
                    stringCount(stdlibEntries.size + 2)
                    for ((id, kind) in stdlibEntries) stringEntry(id, kind)
                    stringEntry(homeId, "home")
                    stringEntry(settingsId, "settings")
                    node(id = 1u, kind = 0x12u, component = 600u, props = emptyList(), childIds = listOf(2u, 3u))
                    node(id = 2u, kind = 0x12u, component = 500u, props = listOf(routeProp to WireValue.StrVal(homeId)), childIds = emptyList())
                    node(id = 3u, kind = 0x12u, component = 500u, props = listOf(routeProp to WireValue.StrVal(settingsId)), childIds = emptyList())
                }.build()

        val tree = ShadowTree(AdapterRegistry.fromStringTable(stdlibEntries.map { (id, k) -> StringTableEntry(id, k) }))
        val transport = MockTransport()
        val executor = FluxExecutor(tree, signals, transport, vmScope = scope, reactiveDispatcher = ReactiveDispatcher.test(dispatcher))
        executor.onError = { throw AssertionError("executor error: $it") }
        executor.receiveFrame(bytes)
        dispatcher.scheduler.runCurrent()

        val router = tree.rootNode ?: error("router root not built")
        assertEquals("router", router.kind)
        // Default (signal 97 unset) → first screen (home, id 2).
        assertEquals(2u, tree.activeChildOf(router)?.id, "default visible screen should be home")

        // RouterNav.navigate("settings") writes the route record to signal 97.
        signals.write(97u, FluxValue.RecordVal(listOf(FluxValue.Field(0u, FluxValue.StrVal(settingsId)))))
        signals.flush()
        tree.reconcileDirty(router.id, setOf(97u))

        // Now the renderer's query must resolve to the settings screen (id 3).
        assertEquals(3u, tree.activeChildOf(router)?.id, "activeChildOf must swap to settings after navigation")
    }

/**
 * Reproduces the REAL tap path: the `RouterNav.navigate` capability is invoked with
 * the VM's `args` register, which for `RouterNav.navigate("settings")` holds a RAW
 * `StrVal(settingsId)` (the compiler emits `LOAD_STR_CONST` + `CALL_CAP`, not a
 * wrapped record). The reader in [ShadowTree.activeChildOf] must accept that
 * shape — if it only unwraps a `RecordVal` it returns null and the router keeps
 * showing Home even after the tap (the reported "go to settings does nothing"
 * bug). This test calls the real capability with a raw string arg so the
 * regression can never hide behind a hand-built `RecordVal` seed.
 */
@Test
fun `router swaps to settings when navigate is called with a raw string arg`() =
    runTest {
        val dispatcher = StandardTestDispatcher(testScheduler)
        val scope = TestScope(dispatcher)
        val signals = SignalGraph()
        val routeProp = fnv1aRoutePropIndex()
        val homeId = 10u
        val settingsId = 11u

        val bytes =
            FrameBuilder()
                .apply {
                    magic()
                    version(1)
                    seq(0)
                    flags(fullTree = true, hasPure = false)
                    patchCount(0)
                    handlerCount(0)
                    stringCount(stdlibEntries.size + 2)
                    for ((id, kind) in stdlibEntries) stringEntry(id, kind)
                    stringEntry(homeId, "home")
                    stringEntry(settingsId, "settings")
                    node(id = 1u, kind = 0x12u, component = 600u, props = emptyList(), childIds = listOf(2u, 3u))
                    node(id = 2u, kind = 0x12u, component = 500u, props = listOf(routeProp to WireValue.StrVal(homeId)), childIds = emptyList())
                    node(id = 3u, kind = 0x12u, component = 500u, props = listOf(routeProp to WireValue.StrVal(settingsId)), childIds = emptyList())
                }.build()

        val tree = ShadowTree(AdapterRegistry.fromStringTable(stdlibEntries.map { (id, k) -> StringTableEntry(id, k) }))
        val transport = MockTransport()
        val executor = FluxExecutor(tree, signals, transport, vmScope = scope, reactiveDispatcher = ReactiveDispatcher.test(dispatcher))
        executor.onError = { throw AssertionError("executor error: $it") }
        executor.receiveFrame(bytes)
        dispatcher.scheduler.runCurrent()

        val router = tree.rootNode ?: error("router root not built")
        assertEquals(2u, tree.activeChildOf(router)?.id, "default visible screen should be home")

        // Exactly what the VM does on a real tap of "Go to Settings".
        val registry = CapabilityRegistry.DEV
        val cellId = registry.lookup(3u, 1u.toUShort())!!.call(FluxValue.StrVal(settingsId), signals)
        assertEquals(97u, cellId, "RouterNav.navigate returns the signal-97 result-cell id")
        signals.flush()
        tree.reconcileDirty(router.id, setOf(97u))

        assertEquals(3u, tree.activeChildOf(router)?.id, "tap of 'Go to Settings' must swap to the settings screen")
    }

/**
 * Reproduces the REAL app wiring: the host builds the executor with the
 * PRIMARY constructor (no explicit `capabilities` arg), exactly as
 * [dev.flux.app.FluxSession] does. Before the fix the primary constructor
 * defaulted to [CapabilityRegistry.default], which has NO `RouterNav.navigate`
 * (cap 3,1) — so a real button tap ran `CALL_CAP(3,1)`, faulted as
 * TYPE_MISMATCH, wrote nothing to signal 97, and the router stayed on Home
 * (the reported "go to settings does not change the view" bug). This test
 * registers a navigate closure, dispatches it through the primary-ctor
 * executor, and asserts the router swaps — it failed before the constructor
 * default was changed to [CapabilityRegistry.DEV].
 */
@Test
fun `primary-ctor executor dispatches Router navigate and swaps the screen`() =
    runTest {
        val dispatcher = StandardTestDispatcher(testScheduler)
        val scope = TestScope(dispatcher)
        val signals = SignalGraph()
        val routeProp = fnv1aRoutePropIndex()
        val homeId = 10u
        val settingsId = 11u

        val bytes =
            FrameBuilder()
                .apply {
                    magic()
                    version(1)
                    seq(0)
                    flags(fullTree = true, hasPure = false)
                    patchCount(0)
                    handlerCount(0)
                    stringCount(stdlibEntries.size + 2)
                    for ((id, kind) in stdlibEntries) stringEntry(id, kind)
                    stringEntry(homeId, "home")
                    stringEntry(settingsId, "settings")
                    node(id = 1u, kind = 0x12u, component = 600u, props = emptyList(), childIds = listOf(2u, 3u))
                    node(id = 2u, kind = 0x12u, component = 500u, props = listOf(routeProp to WireValue.StrVal(homeId)), childIds = emptyList())
                    node(id = 3u, kind = 0x12u, component = 500u, props = listOf(routeProp to WireValue.StrVal(settingsId)), childIds = emptyList())
                }.build()

        // PRIMARY constructor, no `capabilities` arg (the default under test), but
        // with the test reactive dispatcher so the frame build advances synchronously.
        val tree = ShadowTree(AdapterRegistry.fromStringTable(stdlibEntries.map { (id, k) -> StringTableEntry(id, k) }))
        val transport = MockTransport()
        val executor = FluxExecutor(tree, signals, transport, vmScope = scope, reactiveDispatcher = ReactiveDispatcher.test(dispatcher))
        executor.onError = { error("executor error: $it") }
        executor.receiveFrame(bytes)
        dispatcher.scheduler.runCurrent()

        val router = tree.rootNode ?: error("router root not built")
        assertEquals(2u, tree.activeChildOf(router)?.id, "default visible screen should be home")

        // A button's onClick closure: LOAD_STR_CONST r0, settingsId ; CALL_CAP r1, cap=3, method=1, args=r0 ; HALT.
        val navigateBytecode =
            byteArrayOf(
                0xB3.toByte(), // LOAD_STR_CONST (Opcode.kt:0xB3)
                0, // result reg r0
                (settingsId and 0xFFu).toByte(),
                0,
                0,
                0, // string id = settingsId (u32 LE)
                0x90.toByte(), // CALL_CAP
                1, // result reg r1
                3,
                0,
                0,
                0, // capId = 3
                1,
                0, // methodId = 1
                0, // args reg r0
                0x00, // HALT
            )
        executor.registerClosure(100u, navigateBytecode)
        executor.dispatch(100u, dev.flux.host.vm.FluxValue.NullVal)
        dispatcher.scheduler.runCurrent()

        assertEquals(3u, tree.activeChildOf(router)?.id, "real app tap must swap to the settings screen")
    }

/**
 * LANE-B device-only blind spot: a POSITIONAL `Screen("home")` lowers its route
 * to prop index 0, NOT `FNV-1a("route")`. The host reconciler's `routeOf` reads
 * the `route` prop at `ROUTE_PROP_INDEX` (FNV-1a), finds nothing, and navigation
 * silently never swaps (ADR-0045). This test pins the trap on-device: with the
 * route carried at positional index 0, a real `RouterNav.navigate` tap must NOT
 * swap the visible screen — it stays on the first child (home, id 2). If this
 * ever starts swapping, the compiler began lowering positional args to the named
 * prop (closing the blind spot — the intended fix). The correct author fix is the
 * NAMED `Screen(route:)` form (see the G7 tests above).
 */
@Test
fun `positional screen route at index 0 never swaps on navigate`() =
    runTest {
        val dispatcher = StandardTestDispatcher(testScheduler)
        val scope = TestScope(dispatcher)
        val signals = SignalGraph()
        val homeId = 10u
        val settingsId = 11u

        val bytes =
            FrameBuilder()
                .apply {
                    magic()
                    version(1)
                    seq(0)
                    flags(fullTree = true, hasPure = false)
                    patchCount(0)
                    handlerCount(0)
                    stringCount(stdlibEntries.size + 2)
                    for ((id, kind) in stdlibEntries) stringEntry(id, kind)
                    stringEntry(homeId, "home")
                    stringEntry(settingsId, "settings")
                    node(id = 1u, kind = 0x12u, component = 600u, props = emptyList(), childIds = listOf(2u, 3u))
                    // POSITIONAL form: route at prop index 0, not FNV-1a("route").
                    node(id = 2u, kind = 0x12u, component = 500u, props = listOf(0u.toUShort() to WireValue.StrVal(homeId)), childIds = emptyList())
                    node(id = 3u, kind = 0x12u, component = 500u, props = listOf(0u.toUShort() to WireValue.StrVal(settingsId)), childIds = emptyList())
                }.build()

        val tree = ShadowTree(AdapterRegistry.fromStringTable(stdlibEntries.map { (id, k) -> StringTableEntry(id, k) }))
        val transport = MockTransport()
        val executor = FluxExecutor(tree, signals, transport, vmScope = scope, reactiveDispatcher = ReactiveDispatcher.test(dispatcher))
        executor.onError = { error("executor error: $it") }
        executor.receiveFrame(bytes)
        dispatcher.scheduler.runCurrent()

        val router = tree.rootNode ?: error("router root not built")
        assertEquals(2u, tree.activeChildOf(router)?.id, "default visible screen should be home")

        // A real tap of "Go to Settings": LOAD_STR_CONST r0, settingsId ; CALL_CAP r1, (3,1), args=r0 ; HALT.
        val navigateBytecode =
            byteArrayOf(
                0xB3.toByte(), // LOAD_STR_CONST
                0, // result reg r0
                (settingsId and 0xFFu).toByte(),
                0,
                0,
                0, // string id = settingsId (u32 LE)
                0x90.toByte(), // CALL_CAP
                1, // result reg r1
                3,
                0,
                0,
                0, // capId = 3
                1,
                0, // methodId = 1
                0, // args reg r0
                0x00, // HALT
            )
        executor.registerClosure(100u, navigateBytecode)
        executor.dispatch(100u, dev.flux.host.vm.FluxValue.NullVal)
        dispatcher.scheduler.runCurrent()

        // The route prop is at the wrong index, so the reconciler cannot match it
        // to signal 97 → navigation is a no-op and the first screen stays visible.
        assertEquals(
            2u,
            tree.activeChildOf(router)?.id,
            "POSITIONAL screen route must NOT swap — documents the device-only blind spot",
        )
    }

/**
 * FLUX-049 — permission gate. A `CALL_CAP` to a capability whose required OS
 * permission is denied must fault as `CAPABILITY_DENIED` (surfaced as a red
 * banner), never panic into native code and never silently no-op.
 *
 * This drives a real `CALL_CAP` through [FluxBytecodeVM] with a deny-all
 * checker, so it exercises the gate the round-trip `lookup(...).call(...)` tests
 * bypass.
 */
@Test
fun `denied OS permission faults CALL_CAP as CAPABILITY_DENIED not panic`() =
    runTest {
        val signals = SignalGraph()
        val denyAll =
            PermissionChecker { _ -> false }

        // CALL_CAP r1, (1,1), args=r0 ; HALT — Camera.takePicture requires .camera.
        val bytecode =
            byteArrayOf(
                0x90.toByte(), // CALL_CAP
                1, // result reg r1
                1, 0, 0, 0, // capId = 1
                1, 0, // methodId = 1
                0, // args reg r0
                0x00, // HALT
            )

        val result =
            FluxBytecodeVM.run(
                bytecode,
                signals,
                dev.flux.host.vm.FluxValue.NullVal,
                capabilities = CapabilityRegistry.DEV,
                permissions = denyAll,
            )

        assertTrue(result is VmResult.Failure, "denied cap must fail, never succeed")
        assertEquals(
            VmErrorKind.CAPABILITY_DENIED,
            (result as VmResult.Failure).kind,
            "denied cap must surface CAPABILITY_DENIED",
        )
    }

/**
 * FLUX-049 — the gate is fail-closed: an unknown capability id (no permission
 * entry) is treated as denied and faults the same way, not silently resolved.
 */
@Test
fun `unknown capability id is denied not resolved`() =
    runTest {
        val signals = SignalGraph()
        val allowAll =
            PermissionChecker { _ -> true }

        // CALL_CAP r1, (99,1) — capability 99 is not in the host's table.
        val bytecode =
            byteArrayOf(
                0x90.toByte(), // CALL_CAP
                1, // result reg r1
                99, 0, 0, 0, // capId = 99
                1, 0, // methodId = 1
                0, // args reg r0
                0x00, // HALT
            )

        val result =
            FluxBytecodeVM.run(
                bytecode,
                signals,
                dev.flux.host.vm.FluxValue.NullVal,
                capabilities = CapabilityRegistry.DEV,
                permissions = allowAll,
            )

        assertTrue(result is VmResult.Failure, "unknown cap must fail")
        // requiredPermission(99,_) == null -> gate denies before dispatch.
        assertEquals(
            VmErrorKind.CAPABILITY_DENIED,
            (result as VmResult.Failure).kind,
            "unknown cap id is denied (fail-closed)",
        )
    }

/**
 * FLUX-049 — a granted permission resolves the call normally (no gate fault).
 * Confirms the gate only intercepts denied/unknown caps, not happy path.
 */
@Test
fun `granted permission resolves CALL_CAP normally`() =
    runTest {
        val signals = SignalGraph()
        val allowAll =
            PermissionChecker { _ -> true }

        // RouterNav.navigate (3,1) requires PermissionKind.None -> always granted.
        val bytecode =
            byteArrayOf(
                0x90.toByte(), // CALL_CAP
                1, // result reg r1
                3, 0, 0, 0, // capId = 3
                1, 0, // methodId = 1
                0, // args reg r0
                0x00, // HALT
            )

        val result =
            FluxBytecodeVM.run(
                bytecode,
                signals,
                dev.flux.host.vm.FluxValue.NullVal,
                capabilities = CapabilityRegistry.DEV,
                permissions = allowAll,
            )

        assertTrue(result is VmResult.Success, "granted cap must succeed")
    }

/**
 * FLUX-048 — WebView (cap 12) registry entry records `src` in signal 82 and
 * needs no OS permission. Round-trip asserts the cell id + the side effect.
 */
@Test
fun `webview load records src in signal 82`() {
    val signals = SignalGraph()
    val srcId = 240u
    val args =
        dev.flux.host.vm.FluxValue.RecordVal(
            listOf(
                dev.flux.host.vm.FluxValue.Field(
                    0u.toUShort(),
                    dev.flux.host.vm.FluxValue.IntVal(srcId.toLong()),
                ),
            ),
        )
    val cellId = CapabilityRegistry.DEV.lookup(12u, 1u.toUShort())!!.call(args, signals)
    assertEquals(82u, cellId, "WebView.load returns its result-cell id")
    assertEquals(
        dev.flux.host.vm.FluxValue.IntVal(srcId.toLong()),
        signals.read(82u),
        "WebView.load records the requested src into signal 82",
    )
}

/**
 * FLUX-046 — NativeModule (cap 13) registry entry records the requested
 * (name, method) in signal 83 and is gated by `.native`. Round-trip asserts the
 * cell id + the side effect (the host binding performs the real SDK call).
 */
@Test
fun `nativeModule invoke records request in signal 83`() {
    val signals = SignalGraph()
    val nameId = 241u
    val args =
        dev.flux.host.vm.FluxValue.RecordVal(
            listOf(
                dev.flux.host.vm.FluxValue.Field(
                    0u.toUShort(),
                    dev.flux.host.vm.FluxValue.IntVal(nameId.toLong()),
                ),
            ),
        )
    val cellId = CapabilityRegistry.DEV.lookup(13u, 1u.toUShort())!!.call(args, signals)
    assertEquals(83u, cellId, "NativeModule.invoke returns its result-cell id")
    assertEquals(
        dev.flux.host.vm.FluxValue.IntVal(nameId.toLong()),
        signals.read(83u),
        "NativeModule.invoke records the requested SDK call into signal 83",
    )
}

/**
 * FLUX-045 — DeepLink.openURL (cap 10) records the requested url into signal 44
 * through the live [CapabilityRegistry.DEV] registry (the six concrete caps must
 * be reachable from CALL_CAP, not only advertised in the HelloFrame handshake).
 */
@Test
fun `deeplink openURL records url in signal 44 via DEV`() {
    val signals = SignalGraph()
    val urlId = 245u
    val args =
        dev.flux.host.vm.FluxValue.RecordVal(
            listOf(
                dev.flux.host.vm.FluxValue.Field(
                    0u.toUShort(),
                    dev.flux.host.vm.FluxValue.StrVal(urlId),
                ),
            ),
        )
    val cellId = CapabilityRegistry.DEV.lookup(10u, 1u.toUShort())!!.call(args, signals)
    assertEquals(44u, cellId, "DeepLink.openURL returns its result-cell id")
    assertEquals(
        args,
        signals.read(44u),
        "DeepLink.openURL records the requested url (as a StrVal field) into signal 44",
    )
}

/**
 * FLUX-045 — FileSystem.write then read (caps 9,2 / 9,1) round-trips through the
 * live [CapabilityRegistry.DEV] registry; contents persist under a derived signal id.
 */
@Test
fun `filesystem write then read round-trips via DEV`() {
    val signals = SignalGraph()
    val pathId = 246u
    val value = dev.flux.host.vm.FluxValue.StrVal(999u)
    val writeArgs =
        dev.flux.host.vm.FluxValue.RecordVal(
            listOf(
                dev.flux.host.vm.FluxValue.Field(0u.toUShort(), dev.flux.host.vm.FluxValue.StrVal(pathId)),
                dev.flux.host.vm.FluxValue.Field(1u.toUShort(), value),
            ),
        )
    val writeCell = CapabilityRegistry.DEV.lookup(9u, 2u.toUShort())!!.call(writeArgs, signals)
    assertEquals(value, signals.read(writeCell), "FileSystem.write echoes the written value through its result cell")
    assertEquals(value, signals.read(900_000u + pathId), "FileSystem.write persists the value under the derived signal id")

    val readArgs =
        dev.flux.host.vm.FluxValue.RecordVal(
            listOf(
                dev.flux.host.vm.FluxValue.Field(0u.toUShort(), dev.flux.host.vm.FluxValue.StrVal(pathId)),
            ),
        )
    val readCell = CapabilityRegistry.DEV.lookup(9u, 1u.toUShort())!!.call(readArgs, signals)
    assertEquals(value, signals.read(readCell), "FileSystem.read returns the written value")
}

/** FNV-1a (32-bit) hash of "route", matching the wire's `prop_index_for_name`. */
private fun fnv1aRoutePropIndex(): UShort {
    var h: UInt = 0x811c9dc5u
    for (b in "route".toByteArray(Charsets.UTF_8)) {
        h = (h xor b.toUInt()) * 0x1000193u
    }
    return h.toUShort()
}

}
