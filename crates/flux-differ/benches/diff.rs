//! Benchmark for `flux_differ::diff` (FLUX-014 acceptance: 50-node diff < 1 ms).
//!
//! # Module layout (FLUX-088, split of the former 321-line monolith)
//!
//! The benchmark harness (the four `bench_*` fns and the criterion group)
//! lives here; the tree builders it measures against are in [`fixture`].

use criterion::{BenchmarkId, Criterion, criterion_group, criterion_main};
use flux_differ::diff;
use std::hint::black_box;

// A bench target's crate root resolves child modules relative to `benches/`,
// not `benches/diff/` — the explicit path keeps the fixture in the
// `diff/` subdirectory (no `mod.rs`, matching the FLUX-088 convention and the
// `#[path]` idiom used by `flux-cli/src/doctor`).
#[path = "diff/fixture.rs"]
mod fixture;

use fixture::{chain, spliced, wide, with_changed_leaf, with_spliced_append};

fn bench_diff(c: &mut Criterion) {
    let mut group = c.benchmark_group("diff");
    for n in [1usize, 10, 50] {
        let old = chain(n as u32);
        // Mutate every node's prop to force a full Update pass.
        let mut bld = flux_ir::ArenaBuilder::new();
        for i in 1..=n as u32 {
            bld.pack(flux_ir::Node {
                id: flux_syntax::NodeId::from(i),
                kind: if i == 1 {
                    flux_syntax::NodeKind::Component
                } else {
                    flux_syntax::NodeKind::Primitive
                },
                component_id: flux_syntax::ComponentId::from(1u32),
                props: flux_syntax::Props::from_fields(vec![(
                    flux_syntax::PropIdx::from(0u16),
                    flux_syntax::Value::Int(i64::from(i) + 1000),
                )]),
                children: if i == n as u32 {
                    vec![]
                } else {
                    vec![flux_syntax::Child::Node(flux_syntax::NodeId::from(i + 1))]
                },
                handlers: vec![],
                span: flux_syntax::Span::new(0, i * 10, i * 10 + 5),
            });
        }
        let new = bld.finish();
        group.bench_with_input(BenchmarkId::new("prop_mutation", n), &n, |b, _| {
            b.iter(|| diff(black_box(&old), black_box(&new)))
        });
    }
    group.finish();
}

fn bench_diff_identical_subtrees(c: &mut Criterion) {
    // The P3 optimization is the O(1) prop-hash skip: when two subtrees are
    // byte-identical, `props_equal` short-circuits on `props_hash` without
    // walking fields. This benchmark locks in that path (two structurally
    // identical trees → no patches, full hash-skip) against the §3.6 budget:
    // diff of a 50-node tree must stay well under 1 ms.
    let mut group = c.benchmark_group("diff_identical");
    for n in [1usize, 10, 50] {
        let old = chain(n as u32);
        let new = chain(n as u32);
        group.bench_with_input(BenchmarkId::new("no_change", n), &n, |b, _| {
            b.iter(|| diff(black_box(&old), black_box(&new)))
        });
    }
    group.finish();
}

fn bench_diff_large(c: &mut Criterion) {
    // LANE-H T1: large-tree diff budget. The §3.10 50-node < 1 ms gate scales
    // *linearly* with the number of *changed* nodes (the dirty-subset reconcile
    // is O(dirty), not O(tree) — R1), so a single-leaf edit on a 1k tree should
    // land under ~20 ms and on a 10k tree under ~200 ms on CI. We assert the
    // emitted patch set is exactly one `Update` (proving O(changed), not
    // O(tree)) and measure wall-time.
    let mut group = c.benchmark_group("diff_large");
    for n in [1_000u32, 10_000] {
        let old = wide(n);
        let new = with_changed_leaf(&old, n);
        group.bench_with_input(BenchmarkId::new("single_leaf_change", n), &n, |b, _| {
            b.iter(|| {
                let patches = diff(black_box(&old), black_box(&new));
                assert_eq!(
                    patches.len(),
                    1,
                    "a single-leaf edit must emit exactly one Update patch"
                );
                patches
            })
        });
    }
    group.finish();
}

fn bench_diff_list_splice(c: &mut Criterion) {
    // FLUX-079 acceptance: diff two 10k-node arenas differing by a 500-item
    // list splice. The §3.10 diff-50-node budget is sub-millisecond; a 10k
    // reattach-heavy diff is allowed to be larger but must stay well under the
    // linear-in-changed-node bound (no O(n·r·i) blow-up). We assert the emitted
    // patch set is non-empty (the splice produced Inserts/Removes) and measure.
    let mut group = c.benchmark_group("diff_list_splice");
    let n = 10_000u32;
    let offset = 4_000u32;
    let count = 500u32;
    let old = spliced(n);
    let new = with_spliced_append(&old, n, offset, count);
    group.bench_with_input(BenchmarkId::new("ten_k_minus_500_splice", n), &n, |b, _| {
        b.iter(|| {
            let patches = diff(black_box(&old), black_box(&new));
            assert!(
                !patches.is_empty(),
                "a list splice must emit at least one patch"
            );
            patches
        })
    });
    group.finish();
}

criterion_group!(
    benches,
    bench_diff,
    bench_diff_identical_subtrees,
    bench_diff_large,
    bench_diff_list_splice
);
criterion_main!(benches);
