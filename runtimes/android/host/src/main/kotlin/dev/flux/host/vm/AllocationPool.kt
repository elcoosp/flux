package dev.flux.host.vm

// The allocation-pool word model shared by the memory/string op families
// (ADR-0060 — the Kotlin mirror of the Rust oracle's `vm/memory_pool.rs`).
//
// The gas meter bounds *instructions*, not allocation: within the 100k gas
// budget a handler can double a container's size on every `LIST_PUSH`
// (`LIST_PUSH r0, r0`) and exhaust device memory. [FluxBytecodeVM] therefore
// charges the *deep semantic word size* of every value a memory op
// materializes into the running [AllocationCounter] (8 bytes per word, the
// same unit the record/list slot charges use), faulting `MEMORY_EXHAUSTED`
// past [FluxBytecodeVM.MEMORY_CAP_BYTES] — Appendix E §E.6's "16 MB pool".
//
// `valueWords` is iterative with an explicit stack and early-exits just past
// the pool ceiling: the charge faults anyway, and the cap both bounds the
// measurement work per opcode and terminates on a (host-corrupt) cyclic
// value graph.

// One semantic pool word: the slot a scalar value or one list element occupies.
internal const val MEMORY_WORD_BYTES: Long = 8L

// The pool ceiling in words ([FluxBytecodeVM.MEMORY_CAP_BYTES] / 8).
internal val MEMORY_POOL_WORDS: Long = FluxBytecodeVM.MEMORY_CAP_BYTES / MEMORY_WORD_BYTES

/**
 * The deep word size of [value]: one word per scalar or container header, one
 * word per record prop-index slot, one word per child. Mirrors the oracle's
 * `value_words` so both runtimes charge identically on the shared ISA vectors.
 */
internal fun valueWords(value: FluxValue): Long {
    // Fast path: leaves carry no children and need no stack.
    if (value !is FluxValue.ListVal && value !is FluxValue.RecordVal) return 1L
    var total = 0L
    val stack = ArrayDeque<FluxValue>()
    stack.addLast(value)
    while (stack.isNotEmpty()) {
        when (val current = stack.removeLast()) {
            is FluxValue.ListVal -> {
                total += 1L
                for (item in current.items) stack.addLast(item)
            }
            is FluxValue.RecordVal -> {
                total += 1L
                for (field in current.fields) {
                    total += 1L
                    stack.addLast(field.value)
                }
            }
            else -> total += 1L
        }
        if (total > MEMORY_POOL_WORDS) {
            return MEMORY_POOL_WORDS + 1L
        }
    }
    return total
}
