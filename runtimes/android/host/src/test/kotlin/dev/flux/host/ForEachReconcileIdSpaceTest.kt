package dev.flux.host

import dev.flux.host.ReactiveDispatcher
import dev.flux.host.shadow.ShadowTree
import dev.flux.host.shadow.applyFrame
import dev.flux.host.signal.SignalGraph
import dev.flux.host.transport.MockTransport
import dev.flux.host.vm.FluxValue
import dev.flux.host.wire.FrameBuilder
import dev.flux.host.wire.FrameDeserializer
import dev.flux.host.wire.WireValue
import dev.flux.ui.HandlerEvent
import dev.flux.ui.PropsIndex
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.runTest
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertNotNull
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Test

/**
 * T-330 double-mutation tests (the T-336 Phase-3 exit gate requires them
 * "present and green"): ForEach reconcile must use ONE id space end-to-end, so
 * two consecutive list mutations (append, then remove) may never update or
 * resurrect a destroyed row, and an unchanged list must reuse the same derived
 * row identity instead of churning fresh ids.
 *
 * Harness mirrors [ForEachRemoveBugTest]: a ForEach root (id=1) with a Text
 * template row (id=10), list signal 5, itemSlot 9. The frame carries no splice
 * keys, so rows derive their seed from the element index — removing a head
 * element shifts the survivors onto the freed seed and the TAIL row's derived
 * id is the one destroyed, which is exactly the identity the stale-dispatch
 * assertions below pin.
 */
@OptIn(ExperimentalCoroutinesApi::class)
class ForEachReconcileIdSpaceTest {
    private val stdlibKinds = listOf("column", "text", "button", "row", "textinput", "screen", "router")

    private fun stdlibEntries(): List<Pair<UInt, String>> {
        val ids = (100u..106u).toList()
        return ids.zip(stdlibKinds) +
            listOf(200u to "text", 300u to "button", 500u to "screen", 600u to "router")
    }

    /** Builds a closure that appends `elem` to list signal [listSignal]. */
    private fun appendClosure(listSignal: UInt, elem: FluxValue): ByteArray {
        val b = mutableListOf<Byte>()
        fun u32(v: UInt) {
            b.add((v.toInt() and 0xFF).toByte())
            b.add((v.toInt() ushr 8 and 0xFF).toByte())
            b.add((v.toInt() ushr 16 and 0xFF).toByte())
            b.add((v.toInt() ushr 24 and 0xFF).toByte())
        }
        // READ_SIGNAL r0, listSignal
        b.add(0x10.toByte()); b.add(0); u32(listSignal)
        // LOAD_STR_CONST r1, elem.id
        when (elem) {
            is FluxValue.StrVal -> { b.add(0xB3.toByte()); b.add(1); u32(elem.id) }
            else -> error("test only supports StrVal elements")
        }
        // LIST_PUSH r0, r1
        b.add(0x81.toByte()); b.add(0); b.add(1)
        // WRITE_SIGNAL listSignal, r0
        b.add(0x11.toByte()); u32(listSignal); b.add(0)
        // HALT
        b.add(0x00.toByte())
        return b.toByteArray()
    }

    /** Builds a closure that removes the element read from `itemSlot` from the list. */
    private fun removeByItemSlotClosure(listSignal: UInt, itemSlot: UInt): ByteArray {
        val b = mutableListOf<Byte>()
        fun u32(v: UInt) {
            b.add((v.toInt() and 0xFF).toByte())
            b.add((v.toInt() ushr 8 and 0xFF).toByte())
            b.add((v.toInt() ushr 16 and 0xFF).toByte())
            b.add((v.toInt() ushr 24 and 0xFF).toByte())
        }
        // READ_SIGNAL r0, listSignal
        b.add(0x10.toByte()); b.add(0); u32(listSignal)
        // READ_SIGNAL r1, itemSlot
        b.add(0x10.toByte()); b.add(1); u32(itemSlot)
        // LIST_REMOVE_ITEM r0, r1
        b.add(0x88.toByte()); b.add(0); b.add(1)
        // WRITE_SIGNAL listSignal, r0
        b.add(0x11.toByte()); u32(listSignal); b.add(0)
        // HALT
        b.add(0x00.toByte())
        return b.toByteArray()
    }

    /** Builds a full-tree frame seeding `list` into ForEach id=1. */
    private fun forEachFrame(
        stringEntries: List<StringTableEntry>,
        listSignal: UInt,
        itemSlot: UInt,
        list: List<FluxValue.StrVal>,
    ) = FrameBuilder().apply {
        magic()
        version(1)
        seq(0)
        flags(fullTree = true)
        patchCount(0)
        handlerCount(0)
        stringCount(stringEntries.size)
        for ((id, kind) in stringEntries) stringEntry(id, kind)
        node(
            id = 1u,
            kind = 0x12u,
            component = 100u,
            props = emptyList(),
            childIds = listOf(10u),
        )
        node(
            id = 10u,
            kind = 0x10u,
            component = 200u,
            props = listOf(PropsIndex.TEXT_TEXT to WireValue.StrVal(50u)),
            childIds = emptyList(),
        )
        signalMetaEntry(1u, listOf(listSignal), itemSlot = itemSlot)
        signalMetaEntry(10u, listOf(itemSlot))
        stateSeed(listSignal, WireValue.ListVal(list.map { WireValue.StrVal(it.id) }))
    }.build()

    private fun seed(
        signals: SignalGraph,
        listSignal: UInt,
        itemSlot: UInt,
        list: List<FluxValue.StrVal>,
    ) {
        signals.seed(listOf(listSignal to FluxValue.ListVal(list)))
        signals.seed(listOf(itemSlot to FluxValue.NullVal))
    }

    @Test
    fun `two consecutive list mutations never update a destroyed view`() = runTest {
        val dispatcher = StandardTestDispatcher(testScheduler)
        val scope = TestScope(dispatcher)
        val signals = SignalGraph()
        val listSignal = 5u
        val itemSlot = 9u
        val initialList = listOf(FluxValue.StrVal(50u), FluxValue.StrVal(51u), FluxValue.StrVal(52u))
        seed(signals, listSignal, itemSlot, initialList)

        val stringEntries = ArrayList<StringTableEntry>()
        stringEntries += stdlibEntries().map { (id, k) -> StringTableEntry(id, k) }
        stringEntries += listOf(
            200u to "text", 300u to "button",
            50u to "A", 51u to "B", 52u to "C", 53u to "D"
        ).map { (id, k) -> StringTableEntry(id, k) }

        val bytes = forEachFrame(stringEntries, listSignal, itemSlot, initialList)
        val frame = FrameDeserializer.deserialize(bytes)
        val tree = ShadowTree(AdapterRegistry.fromStringTable(stringEntries))
        val transport = MockTransport()
        val executor = FluxExecutor(tree, signals, transport, scope, ReactiveDispatcher.test(dispatcher))
        executor.materializationSignals.write(listSignal, signals.read(listSignal)!!)
        executor.materializationSignals.flush()

        val root = tree.applyFrame(frame, executor)
        assertNotNull(root)
        assertEquals(3, root!!.children.size, "ForEach with 3-element list must render 3 rows")

        val appendHandler = appendClosure(listSignal, FluxValue.StrVal(53u))
        executor.registerClosure(5u, appendHandler)
        val removeHandler = removeByItemSlotClosure(listSignal, itemSlot)
        executor.registerClosure(6u, removeHandler)

        // Mutation 1: append D → [A, B, C, D].
        executor.dispatch(HandlerEvent(5u, 0u))
        dispatcher.scheduler.runCurrent()
        signals.flush()
        assertEquals(4, (signals.read(listSignal) as? FluxValue.ListVal)?.items?.size)
        assertEquals(4, root.children.size, "ForEach must re-expand to 4 rows after append")

        // Row A's derived id and row D's derived id (the tail the next removal
        // destroys, since index-seeded rows shift onto the freed seed).
        val rowAId = root.children
            .first { child -> (tree.forEachRowContext[child.id]?.second as? FluxValue.StrVal)?.id == 50u }
            .id
        val rowDId = root.children
            .first { child -> (tree.forEachRowContext[child.id]?.second as? FluxValue.StrVal)?.id == 53u }
            .id
        assertTrue(rowAId in tree.nodes && rowDId in tree.nodes, "both rows must be live before the removal")

        // Mutation 2: remove A → [B, C, D]; the tail row (D's old id) is destroyed.
        executor.dispatch(HandlerEvent(6u, rowAId))
        dispatcher.scheduler.runCurrent()
        signals.flush()

        assertEquals(3, (signals.read(listSignal) as? FluxValue.ListVal)?.items?.size)
        assertEquals(3, root.children.size)
        assertTrue(rowDId !in tree.nodes, "destroyed tail row must be pruned from the node table")
        assertTrue(rowDId !in tree.forEachRowContext, "destroyed tail row must be pruned from the row context")

        // The double-mutation invariant: dispatching at the DESTROYED row id
        // must never resurrect or update it — seedRowContext early-returns on
        // a pruned id, the stale closure is a no-op, and the tree is untouched.
        val nodesBefore = tree.nodes.keys
        val childrenBefore = root.children.map { it.id }
        val contextBefore = tree.forEachRowContext.keys
        executor.dispatch(HandlerEvent(6u, rowDId))
        dispatcher.scheduler.runCurrent()
        signals.flush()

        assertEquals(3, (signals.read(listSignal) as? FluxValue.ListVal)?.items?.size, "stale dispatch must not mutate the list")
        assertEquals(childrenBefore, root.children.map { it.id }, "stale dispatch must not change row children")
        assertEquals(nodesBefore, tree.nodes.keys, "stale dispatch must not create or resurrect any node")
        assertEquals(contextBefore, tree.forEachRowContext.keys, "stale dispatch must not re-register the destroyed row")
    }

    @Test
    fun `reconcile reuses row identity when list is unchanged`() = runTest {
        val dispatcher = StandardTestDispatcher(testScheduler)
        val scope = TestScope(dispatcher)
        val signals = SignalGraph()
        val listSignal = 5u
        val itemSlot = 9u
        val list = listOf(FluxValue.StrVal(50u), FluxValue.StrVal(51u), FluxValue.StrVal(52u))
        seed(signals, listSignal, itemSlot, list)

        val stringEntries = ArrayList<StringTableEntry>()
        stringEntries += stdlibEntries().map { (id, k) -> StringTableEntry(id, k) }
        stringEntries += listOf(
            200u to "text", 300u to "button",
            50u to "A", 51u to "B", 52u to "C"
        ).map { (id, k) -> StringTableEntry(id, k) }

        val bytes = forEachFrame(stringEntries, listSignal, itemSlot, list)
        val frame = FrameDeserializer.deserialize(bytes)
        val tree = ShadowTree(AdapterRegistry.fromStringTable(stringEntries))
        val transport = MockTransport()
        val executor = FluxExecutor(tree, signals, transport, scope, ReactiveDispatcher.test(dispatcher))
        executor.materializationSignals.write(listSignal, signals.read(listSignal)!!)
        executor.materializationSignals.flush()

        val root = tree.applyFrame(frame, executor)
        assertNotNull(root)
        assertEquals(3, root!!.children.size, "ForEach with 3-element list must render 3 rows")
        val childIdsAfterFirstFrame = root.children.map { it.id }

        // Re-apply the SAME frame with an UNCHANGED list: the derived row ids
        // must be reused (keyed reconciliation never recreates existing nodes).
        val reapplied = tree.applyFrame(frame, executor)
        assertNotNull(reapplied)
        assertEquals(
            childIdsAfterFirstFrame,
            reapplied!!.children.map { it.id },
            "row identity must be reused when the list is unchanged",
        )
        assertEquals(
            listOf(50u, 51u, 52u),
            reapplied.children.map {
                (tree.forEachRowContext[it.id]?.second as? FluxValue.StrVal)?.id ?: 0u
            },
            "reused rows must still bind their own list element",
        )
        assertEquals(3, reapplied.children.size, "still 3 rows after re-apply")

        // One id space end-to-end (T-330/T-331): every derived row id carries a
        // derived-id marker bit and can therefore never collide with a real
        // server node id in the low half (collision guard, T-331 step 4).
        for (id in childIdsAfterFirstFrame) {
            assertTrue(
                (id and 0xC0000000u) != 0u,
                "derived id 0x${id.toString(16)} must carry a row/child marker bit",
            )
        }
    }
}
