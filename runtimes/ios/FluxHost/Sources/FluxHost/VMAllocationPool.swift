import Foundation

/// The allocation-pool word model shared by the memory/string op families
/// (ADR-0060 — the Swift mirror of the Rust oracle's `vm/memory_pool.rs` and
/// the Kotlin host's `AllocationPool.kt`).
///
/// The gas meter bounds *instructions*, not allocation: within the 100k gas
/// budget a handler can double a container's size on every `LIST_PUSH`
/// (`LIST_PUSH r0, r0`) and exhaust device memory. The VM therefore charges
/// the *deep semantic word size* of every value a memory op materializes
/// into the running allocation counter (8 bytes per word, the same unit the
/// record/list slot charges use), faulting `MemoryExhausted` past
/// `FluxBytecodeVM.allocationBudget` — Appendix E §E.6's "16 MB pool".
enum VMAllocationPool {
    /// One semantic pool word: the slot a scalar value or one list element
    /// occupies (the unit the hosts' field/slot charges use).
    static let wordBytes: UInt64 = 8

    /// The pool ceiling in words (`FluxBytecodeVM.allocationBudget` / 8).
    static let poolWords: UInt64 = FluxBytecodeVM.allocationBudget / wordBytes

    /// The deep word size of `value`: one word per scalar or container header,
    /// one word per record prop-index slot, one word per child. Mirrors the
    /// oracle's `value_words` and Kotlin's `valueWords` so all three runtimes
    /// charge identically on the shared ISA vectors.
    ///
    /// Iterative with an explicit stack and early-exits just past `poolWords`:
    /// the charge faults anyway, and the cap bounds the measurement work per
    /// opcode.
    static func valueWords(_ value: FluxValue) -> UInt64 {
        switch value {
        case .list, .record:
            break
        default:
            return 1
        }
        var total: UInt64 = 0
        var stack: [FluxValue] = [value]
        while let current = stack.popLast() {
            switch current {
            case .list(let items):
                total += 1
                stack.append(contentsOf: items)
            case .record(let fields):
                total += 1
                for field in fields {
                    total += 1
                    stack.append(field.value)
                }
            default:
                total += 1
            }
            if total > poolWords {
                return poolWords + 1
            }
        }
        return total
    }
}
