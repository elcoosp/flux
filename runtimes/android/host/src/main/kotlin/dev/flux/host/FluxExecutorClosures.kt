package dev.flux.host

import dev.flux.host.vm.Decoder
import dev.flux.host.vm.FluxBytecodeVM
import dev.flux.host.vm.VmResult
import kotlin.coroutines.EmptyCoroutineContext

/**
 * Closure + lifecycle registries for [FluxExecutor] (FLUX-088 slice 14): the
 * state root stays in `FluxExecutor.kt`; this module owns the handler-closure
 * table (registration, decode caching, lookup), the node lifecycle hooks
 * (`onMount`/`onCleanup`, spec task 5 §18.4) and the offline `.flux`-source
 * decode a VM fault needs.
 */

/** The closure-table entry for [handlerId]. */
internal fun FluxExecutor.closureFor(handlerId: UInt): FluxExecutor.Closure? = closures[handlerId]

/** Registers a closure's bytecode under [handlerId] (replayed by dispatch). */
public fun FluxExecutor.registerClosure(
    handlerId: UInt,
    bytecode: ByteArray,
) {
    closures[handlerId] = decodeClosure(bytecode)
}

/** Builds a [FluxExecutor.Closure], decoding its bytecode into instructions once. */
internal fun FluxExecutor.decodeClosure(bytecode: ByteArray): FluxExecutor.Closure {
    val instructions = runCatching { Decoder.decodeProgram(bytecode) }.getOrDefault(emptyList())
    return FluxExecutor.Closure(bytecode, instructions)
}

/** Registers the [onMount][FluxExecutor.LifecycleHooks]/[onCleanup] bytecode for node [nodeId]. */
public fun FluxExecutor.registerLifecycle(
    nodeId: UInt,
    hooks: FluxExecutor.LifecycleHooks,
) {
    lifecycle[nodeId] = hooks
}

/** Runs [nodeId]'s `onMount` closure (no-op when none is registered). */
internal fun FluxExecutor.onNodeCreated(nodeId: UInt) {
    val hooks = lifecycle[nodeId] ?: return
    val code = hooks.onMount ?: return
    runLifecycle(code)
}

/** Runs [nodeId]'s `onCleanup` closure (no-op when none is registered). */
internal fun FluxExecutor.onNodeRemoved(nodeId: UInt) {
    val hooks = lifecycle[nodeId] ?: return
    val code = hooks.onCleanup ?: return
    runLifecycle(code)
    lifecycle.remove(nodeId)
}

/** Evaluates a lifecycle closure inline (the VM is a pure CPU evaluation). */
private fun FluxExecutor.runLifecycle(bytecode: ByteArray) {
    val result =
        FluxBytecodeVM.run(bytecode, signals, dev.flux.host.vm.FluxValue.NullVal, stringResolver, capabilities)
    if (result is VmResult.Failure) {
        reactiveDispatcher.dispatcher.dispatch(EmptyCoroutineContext) {
            onError?.invoke(FluxError(kind = FluxErrorKind.RUNTIME, message = "lifecycle: ${result.kind.name} @${result.offset}"))
        }
    }
}
