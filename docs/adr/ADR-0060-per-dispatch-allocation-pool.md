# ADR-0060 — Per-dispatch allocation pool: charge the deep word size of every materialized value

- **Status:** Accepted
- **Date:** 2026-12-29
- **Scope:** all three bytecode VMs (`flux-vm-ref`, Swift `FluxBytecodeVM`, Kotlin `FluxBytecodeVM`)
- **Supersedes:** — (implements the unenforced `MemoryExhausted` mechanism of Appendix E §E.6; complements ADR-0021 gas accounting, which it does not touch)

## Context

Appendix E §E.6 defines a second VM safety mechanism besides the gas meter:
`MemoryExhausted — "Allocation exceeds 16 MB pool" — raise error, top-level
catch, red banner`. The gas meter (ADR-0021: 1 gas per non-`HALT`
instruction, 100,000 budget) bounds **instructions**, not **allocation** —
and the two production hosts implemented the pool as a *flat* byte counter
(`ALLOC_RECORD`/`ALLOC_LIST` charge `field_count * 8`; `LIST_PUSH` charged a
flat `8`), while the Rust oracle declared the `VmErrorKind::MemoryExhausted`
variant but **never raised it at all**.

The roadmap §2.0.6 deliverable ("Fuzz the capability dispatch path the same
way LANE-D fuzzed the wire") landed the `dispatch_cap` cargo-fuzz target
(this change set), and the harness found the hole on its first run: a
**125-byte program of repeated `LIST_PUSH r0, r0`** — each push clones the
list into itself, doubling its deep size — reached **2.3 GB RSS** and an
OOM abort, entirely inside the 100,000-instruction gas budget. The same
accounting shape is exploitable on both hosts (Kotlin's `toMutableList()`
push copies the backing array each push; Swift's value semantics retain the
pre-push buffer chain), so this is a cross-runtime remote-DoS class, not an
oracle-local bug: a compromised dev server pushing one crafted handler
blob can OOM any host app.

## Decision

The pool charges the **deep semantic word size** (8 bytes per word, the unit
the hosts' existing slot charges already use) of every value an opcode
**materializes**, checked **before** the allocation is performed, against a
**per-dispatch** counter that starts fresh for `run` and for `resume`
(the hosts' existing semantics; `SuspendState` carries no counter):

| Op | Charge | Rust | Kotlin | Swift |
|---|---|---|---|---|
| `ALLOC_RECORD r, count` | `count * 8` | new | existing | existing (`count * 16`, pre-existing divergence) |
| `ALLOC_LIST r, cap` | `cap * 8` | new | existing | existing (`8` flat; Swift allocates empty and ignores `cap`, pre-existing divergence) |
| `LIST_PUSH l, v` | `valueWords(v) * 8` | new | **changed** (was flat `8`) | **changed** (was flat `8`) |
| `LIST_INSERT l, i, v` | `valueWords(v) * 8` | new | new | new |
| `LIST_CONCAT d, a, b` | `(valueWords(a) + valueWords(b)) * 8` | new | new | new |
| `LIST_GET d, l, i` | `valueWords(elem) * 8` | new | new | new |
| `SET_FIELD o, i, v` | `valueWords(v) * 8` | new | new | new |
| `GET_FIELD / EXTRACT_FIELD` | `valueWords(field) * 8` (+ the record copy the oracle clones) | new | new | new |
| `RECORD_EQ d, a, b` | `(valueWords(a) + valueWords(b)) * 8` | new | new | new |
| `LIST_REMOVE_ITEM l, v` | `valueWords(v) * 8` | new | new | new |
| `STR_CONCAT` / `TO_STRING` | word-rounded byte length of the materialized text | new | new | new |
| `READ_SIGNAL` / `WRITE_SIGNAL` / `CALL_CAP` args / `MOV` / `LOAD_*` / arith & compare operands | `valueWords(...) * 8` | new | oracle-only (the hosts' reference/COW value models do not deep-copy these; documented divergence) | oracle-only (same) |

`valueWords` counts one word per scalar or container header, one word per
record prop-index slot, and one word per child — a deterministic function of
the *value* (not of host object graphs), so the three runtimes agree on the
shared ISA vectors. It is computed **iteratively with an explicit stack**
(recursion on a deeply nested value would stack-overflow and defeat the very
bound it enforces) and **early-exits just past the pool ceiling** (`2,000,000`
words): the charge faults anyway, the measurement work per opcode is capped,
and a host-corrupt cyclic value graph cannot loop forever. The counter faults
at `>= POOL` (Kotlin's existing comparison; Swift's strict `>` is a ≤ 8-byte
granularity divergence on the boundary input only).

The unified vector `tests/isa-vectors/memory_pool_self_push_doubling.json`
(`ALLOC_LIST r0, 0` + 21 × `LIST_PUSH r0, r0`) pins the exact crossing
(`MemoryExhausted` at gas-used 22) on all three runtimes via the existing
ISA-conformance runners. `gas_used` and all existing golden vectors are
unaffected: the pool only changes behavior for programs allocating past
16,000,000 bytes, which no vector approaches.

## Consequences

**Positive**
- Appendix E §E.6's `MemoryExhausted` is finally *implemented* everywhere,
  not just declared; both hosts lose the unbounded-RSS DoS the fuzzer
  demonstrated.
- The fuzz gate (`wire-fuzz.yml` → `dispatch_cap`, 60 s per run) is stable
  green: total charged bytes per dispatch ≤ the pool, so total interpreter
  work (and RSS) is bounded on attacker-controlled bytecode.
- ADR-0021's normative 1-gas-per-instruction rule and every vector's
  `expected_gas_used` are untouched.

**Negative**
- The hosts' flat `+8` `LIST_PUSH` charge was part of their pinned behavior;
  Kotlin/Swift tests that hand-computed charges for push-heavy programs
  (none existed) would need updating. Existing suites (Kotlin 247 tests,
  Rust 34+vector) pass unchanged.
- The oracle charges strictly more sites than the hosts (see table) — a
  documented divergence, invisible to vectors because the extra sites charge
  values the pool has already bounded.

**Neutral**
- `allocList` on Swift still ignores the `cap` operand (pre-existing host
  divergence in *allocation shape*, not in fault behavior); aligning it is
  host-rendering work outside this ADR's security scope.

## Evidence

- Fuzz artifact: `dispatch_cap`, 125-byte input, 2,312 MB RSS at the 2048 MB
  libFuzzer limit (the doubling `LIST_PUSH r0, r0` stream). After this
  change the same artifact runs clean and 2.35M fuzz execs complete with
  zero findings.
- Oracle pins: `crates/flux-vm-ref/tests/capability_dispatch_gate.rs`
  (`self_push_doubling_faults_memory_exhausted_not_oom`,
  `alloc_list_flood_faults_memory_exhausted`, `pool_is_fresh_per_dispatch`,
  `str_concat_of_large_strings_faults_memory_exhausted`).
- Kotlin pins: `RuntimeFixesTest.self-push doubling fails with
  MemoryExhausted inside the gas budget` (+ the vector via `IsaConformance`).
- Swift pin: `RuntimeGapTests.testSelfPushDoublingErrorsMemoryExhausted`
  (+ the vector via the iOS conformance runner, CI).

## References

- Appendix E §E.6 (error table), §E.3 (entry budget).
- ADR-0021 (gas accounting — unchanged), ADR-0023/0024 (error-kind precedent).
- docs/roadmaps/flux-roadmap-to-1.0.md §2.0.6 ("Fuzz the capability dispatch
  path").
- ADR-0057 (capability threat model — the dispatch seam this pool hardens).
