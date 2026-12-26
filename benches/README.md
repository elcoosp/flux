# LANE-H — large-tree benchmark numbers vs §3.10 budgets

Measured on an Apple-Silicon host with the workspace `bench` profile
(`criterion` 0.8, `cargo bench`). Each number is the median of 100 samples.
The §3.10 budgets are quoted from `AGENTS.md`; the CI gates for the large
trees are the linear scales proposed in `LANE-H-perf-budgets.md`.

All three large-tree benches land **inside** their budgets. No `#[ignore]`,
no relaxed constant — the differ's structural fast-path (T2) is what keeps
the 10k-node diff at O(changed) instead of O(tree).

The FLUX-056 large-list scroll bench below (added 2026-12) extends this
document from three benches to four.

## Differ — `bench_diff_large` (`crates/flux-differ/benches/diff.rs`)

Diff of an N-node tree with exactly one changed leaf (measured wall-time):

| Tree size | Measured (median) | CI gate (LANE-H) | §3.10 ref (50-node) |
|---|---|---|---|
| 1,000 nodes | 301.56 µs | < 20 ms | diff 50 nodes < 1 ms |
| 10,000 nodes | 4.07 ms | < 200 ms | (scaled) |

The bench asserts exactly **one** `Update` patch is emitted, proving the
diff is O(changed), not O(tree). The win comes from the T2 optimization in
`diff()`: a precomputed `children_hash` (order-sensitive fold over child
`NodeId`s) lets structurally-identical nodes short-circuit before any
`AHashSet`/`Vec` allocation for `child_ids`/`child_order`.

## VM eval — `bench_vm_eval_large` (`crates/flux-vm-ref/benches/vm_eval_large.rs`)

A 50-instruction `READ_SIGNAL`/`WRITE_SIGNAL` handler over a 10,000-signal
`InMemorySignals` graph:

| Workload | Measured (median) | §3.10 budget |
|---|---|---|
| 50-instr handler, 10k signals | 442.92 µs | VM eval 50-instr handler < 2 ms |

No allocation-pressure change was needed in the decode/eval hot path: the
reference VM already reuses its signal store and the 50-instruction program
expands to ~300 bytes, comfortably under the 16 MiB per-dispatch alloc cap
(`FluxBytecodeVM`/`FluxExecutor`).

## Pipeline — `bench_pipeline_large` (`crates/flux-devserver/benches/pipeline_large.rs`)

Full `parse → lower → wire` (Init) for a synthetic `compo` whose `Column`
body contains N sibling `Text` nodes (no `.flux` fixture on disk; generated
in the bench). The bench asserts the lowered arena actually carries the
expected node count so it is not measuring an empty tree.

| App size | Measured (median) | §3.10 end-to-end budget |
|---|---|---|
| 1,000 nodes | 3.44 ms | "Save → pixels < 100 ms" |
| 10,000 nodes | 51.07 ms | "Save → pixels < 100 ms" |

These are measured on the dev server / build host (no rendering), so they are
a floor, not the full pixel budget — but both are well inside the 100 ms gate.

## Large-list scroll — `large_list_scroll` (`crates/flux-perf-harness/benches/large_list_scroll.rs`)

FLUX-056: the dev-loop frame core for one scroll frame on a large list,
measured in-process with no transport or device — reference-VM dispatch of a
real lowered handler → `DispatchReport` wire frame → server minimal-patch
emission → `Delta` serialization. This is the honest server-side baseline for
the §3.10 scroll budget until a device runner exists; the on-device tiers add
view mutation, layout and raster on top of it (those are FLUX-066's host
harnesses, gated separately).

The bench runs the real `Pipeline` compile → dispatch → emit seam at the
1k/10k row scale points, emits `MetricRecord` JSON per group (`scroll-frame`,
`dirty-reconcile-size`, `full-reconcile-size`), and the release numbers are
gated against §3.10 by `tests/large_list_scroll_gate.rs` and the
`ci_ondevice` example in `perf-harness.yml` — a regression fails CI. The
reconciliation ratio is pinned at both sizes (dirty ≈ full on the dev-loop
core: one changed signal repaints one row's handler, not the tree).

Measured on the Linux CI sandbox (release profile, 60 samples per group,
median):

| Rows | scroll-frame p50 | scroll-frame p95 | Gate | Reconciliation ratio |
|---|---|---|---|---|
| 1,000 | 0.415 ms | 0.471 ms | < 100 ms | 1000/1003 ≈ 999/1000 |
| 10,000 | 5.634 ms | 5.750 ms | < 100 ms | 10000/10003 ≈ 999/1000 |

## T3 — lazy prop materialization

Not applicable on the devserver `Init` path: prop materialization / the
dirty-subset reconcile lives in the host adapter kits (`adapters/ui-*`) and
the iOS `ShadowTreeReconciler`, not in `flux-devserver`. The dirty-subset
win the lane asks for is delivered instead by the differ's O(changed)
structural skip (T2) above, which is where the whole-tree walk actually
happened.

## How to reproduce

```sh
cargo bench -p flux-differ          --bench diff       diff_large
cargo bench -p flux-vm-ref          --bench vm_eval_large
cargo bench -p flux-devserver       --bench pipeline_large
cargo bench -p flux-perf-harness    --bench large_list_scroll
```

If a budget is ever exceeded, profile before raising the constant:

```sh
cargo bench -p flux-differ --bench diff diff_large -- --profile-time=5
```
