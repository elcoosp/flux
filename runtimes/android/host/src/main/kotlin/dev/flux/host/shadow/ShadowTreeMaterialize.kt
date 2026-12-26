package dev.flux.host.shadow

import dev.flux.host.FluxExecutor as HostExecutor
import dev.flux.host.vm.FluxBytecodeVM
import dev.flux.host.vm.StringResolver
import dev.flux.host.vm.VmResult
import dev.flux.host.wire.NodeSignalMeta
import dev.flux.host.wire.toKitValue
import dev.flux.ui.Props

/**
 * Prop materialization for [ShadowTree] (FLUX-088 split): the ADR-0027
 * prop-thunk evaluation (running a node's thunk bytecode against the live
 * signal graph and mapping the result `Record` into a kit [Props]) plus the
 * R1 signal-dependency extraction from raw wire values.
 */

/** The int-valued props of [props] are treated as reads of those signal ids (R1, iOS parity). */
internal fun signalDepsFrom(props: List<Pair<UShort, dev.flux.host.wire.WireValue>>): MutableSet<UInt> {
    val set = LinkedHashSet<UInt>()
    for ((_, value) in props) {
        if (value is dev.flux.host.wire.WireValue.IntVal) set.add(value.value.toUInt())
    }
    signalDepsFromWireInto(props, set)
    return set
}

private fun signalDepsFromWireInto(
    props: List<Pair<UShort, dev.flux.host.wire.WireValue>>,
    set: MutableSet<UInt>,
) {
    for ((_, value) in props) {
        when (value) {
            is dev.flux.host.wire.WireValue.IntVal -> set.add(value.value.toUInt())
            is dev.flux.host.wire.WireValue.ListVal -> for (item in value.items) collectInts(item, set)
            is dev.flux.host.wire.WireValue.RecordVal -> for (f in value.fields) collectInts(f.value, set)
            else -> Unit
        }
    }
}

private fun collectInts(
    value: dev.flux.host.wire.WireValue,
    set: MutableSet<UInt>,
) {
    when (value) {
        is dev.flux.host.wire.WireValue.IntVal -> set.add(value.value.toUInt())
        is dev.flux.host.wire.WireValue.ListVal -> value.items.forEach { collectInts(it, set) }
        is dev.flux.host.wire.WireValue.RecordVal -> value.fields.forEach { collectInts(it.value, set) }
        else -> Unit
    }
}

/** Materializes a kit [Props] from raw wire values. */
internal fun ShadowTree.kitFromWire(
    fields: List<Pair<UShort, dev.flux.host.wire.WireValue>>,
    stringLookup: (UInt) -> String? = { null },
): Props =
    Props(
        fields.map {
            dev.flux.ui.Props
                .Field(it.first, it.second.toKitValue(stringLookup))
        },
    )

/**
 * ADR-0027 (FA-IRWIRE) prop-thunk materialisation. For a dynamic node whose
 * `signalMeta` carries a `thunk`, runs that thunk against the live signal
 * graph (via the executor's VM) and maps its result `Record` (in `r1`) into a
 * kit [Props] using the captured `layout` (record position → `PropIdx`).
 *
 * Strings produced by the thunk's `TO_STRING`/`STR_CONCAT` are interned into
 * the VM's own [StringResolver] (not the frame's string table), so they must
 * be resolved through that resolver here — passing the VM-interned id through
 * to [kitFromWire] would render interpolated text as a raw numeric id. Falls
 * back to [kitFromWire] over the shipped raw fields when the node has no
 * thunk or the thunk cannot be evaluated.
 */
internal fun ShadowTree.materializeProps(
    wireProps: List<Pair<UShort, dev.flux.host.wire.WireValue>>,
    nodeId: UInt,
): Props {
    val meta = signalMeta[nodeId] ?: signalMetaOverride[nodeId]
    val thunk = meta?.thunk
    val bytecode = thunk?.let { thunkBlobs[thunkKey(it.hash)] }
    val host = executorRef as? HostExecutor
    val base: Props =
        if (meta != null && thunk != null && bytecode != null && host != null) {
            thunkProps(meta, bytecode, host) ?: kitFromWire(wireProps, stringLookup)
        } else {
            kitFromWire(wireProps, stringLookup)
        }
    return base
}

/**
 * Runs the prop-thunk [bytecode] and maps its positional result `Record`
 * onto `meta.layout` — field `pos` holds the value stored under
 * `meta.layout[pos]` (the canonical `PropIdx`). Read by position, not by key
 * (Appendix C / ADR-0027 prop-thunk contract). User *data* records (e.g. an
 * appended `Task`) are canonical-keyed but read by the thunk via `GET_FIELD`
 * (lookup by canonical key), never positionally here. Returns `null` when the
 * thunk faulted or produced no record (caller falls back to the raw props).
 */
private fun ShadowTree.thunkProps(
    meta: NodeSignalMeta,
    bytecode: ByteArray,
    host: HostExecutor,
): Props? {
    val result =
        FluxBytecodeVM.run(
            bytecode,
            host.materializationSignals,
            dev.flux.host.vm.FluxValue.NullVal,
            host.materializationStrings,
        )
    val record =
        (result as? VmResult.Success)
            ?.outcome
            ?.registers
            ?.getOrNull(1) as? dev.flux.host.vm.FluxValue.RecordVal
            ?: return null
    val fields = ArrayList<dev.flux.ui.Props.Field>(meta.layout.size)
    for ((pos, propIdx) in meta.layout.withIndex()) {
        if (pos >= record.fields.size) break
        fields.add(
            dev.flux.ui.Props.Field(
                propIdx,
                record.fields[pos].value.toKitValue(host.materializationStrings),
            ),
        )
    }
    return Props(fields)
}

/**
 * Converts a VM [dev.flux.host.vm.FluxValue] (thunk result) into the kit
 * [dev.flux.ui.FluxValue], resolving `StrVal` ids through [resolver] so
 * interpolated text survives. (Distinct from `dev.flux.host.wire.toKitValue`,
 * which converts wire values — this one converts VM register values.)
 */
private fun dev.flux.host.vm.FluxValue.toKitValue(resolver: dev.flux.host.vm.StringResolver): dev.flux.ui.FluxValue =
    when (this) {
        is dev.flux.host.vm.FluxValue.IntVal ->
            dev.flux.ui.FluxValue
                .Int(value)
        is dev.flux.host.vm.FluxValue.FloatVal ->
            dev.flux.ui.FluxValue
                .Float(value)
        is dev.flux.host.vm.FluxValue.BoolVal ->
            dev.flux.ui.FluxValue
                .Bool(value)
        is dev.flux.host.vm.FluxValue.StrVal ->
            dev.flux.ui.FluxValue
                .Str(resolver.resolve(id))
        dev.flux.host.vm.FluxValue.NullVal -> dev.flux.ui.FluxValue.Null
        is dev.flux.host.vm.FluxValue.HandlerRefVal ->
            dev.flux.ui.FluxValue
                .HandlerRef(handlerId)
        is dev.flux.host.vm.FluxValue.ListVal ->
            dev.flux.ui.FluxValue
                .List(items.map { it.toKitValue(resolver) })
        is dev.flux.host.vm.FluxValue.RecordVal ->
            dev.flux.ui.FluxValue.Record(
                fields.map {
                    dev.flux.ui.FluxValue
                        .Field(it.index, it.value.toKitValue(resolver))
                },
            )
    }
