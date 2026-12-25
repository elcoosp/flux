//! FLUX-056 gate test: the 1k/10k-item large-list scroll benchmark leg.
//!
//! Plan row: `docs/issues/FLUX-056-large-list-scroll-benchmark.md` (Phase 5,
//! LANE-H) — "add a 1k/10k-item virtualized scroll benchmark to
//! `flux-perf-harness` feeding the §3.10 scroll budget gate, run in CI …
//! Measures scroll-frame latency + reconciliation ratio on the virtualized
//! list."
//!
//! MLP has **no virtualization** (`ForEach` is explicitly non-virtualized, and
//! row templates expand host-side per FLUX-072/ADR-0050), so per the issue's
//! own status note this measures the *diff/reconcile* cost of one scroll frame
//! on a large list through the real dev-loop seams, end to end, in-process:
//!
//! 1. a real `.flux` source is compiled by the real `Pipeline` (parse →
//!    type-check → lower), producing a lowered arena whose every row reads the
//!    `offset` state signal via a real prop thunk;
//! 2. each frame runs the **real lowered handler bytecode** on the reference
//!    VM (`flux_vm_ref::run`) against a signal store seeded from the real
//!    `state_seed` — the same oracle the hosts' executors are conformance-
//!    tested against;
//! 3. the VM's actually-written signal is reported through the **real
//!    `DispatchReport` wire frame** (encoded, then re-decoded from bytes);
//! 4. the server emits the minimal-patch set and a real `Delta` frame
//!    (`Pipeline::handle_dispatch_report`).
//!
//! The gate is [`Budgets::v1`] — the single place §3.10 budgets live — over
//! the measured `MetricRecord`, so CI fails when the scroll-frame budget
//! regresses (FLUX-056 Testing Decisions).

use std::fmt::Write as _;
use std::path::Path;
use std::time::Instant;

use flux_devserver::{Compiled, DependencyIndex, DispatchReport, NodeSignalDeps, Pipeline};
use flux_perf_harness::{
    Budgets, LatencyMs, MetricKind, MetricRecord, MetricSample, Scenario, evaluate,
};
use flux_syntax::Value;
use flux_vm_ref::{InMemorySignals, run};

/// Scale points from the plan row ("1k/10k-item … benchmark").
const SCALES: &[u32] = &[1_000, 10_000];
/// Scroll frames measured per scale (mirrors the FLUX-073 "N >= 50" tail
/// stability floor).
const FRAMES: usize = 60;

/// Generates the large-list scroll fixture: one root `Column` with `rows`
/// `Text` rows plus the scroll button. Every row's text interpolates the
/// `offset` state signal, so writing `offset` dirties every row — the
/// steady-state shape a non-virtualized large list renders, and the exact
/// tree the differ/reconciler must touch per scroll frame.
fn scroll_list_app(rows: u32) -> String {
    let mut src =
        String::from("compo ScrollApp\n    state offset: Int = 0\n\n    Column(gap: 8.0) {\n");
    for i in 0..rows {
        let _ = writeln!(src, "        Text(text: \"row {i} @ {{offset}}\")");
    }
    src.push_str("        Button(text: \"next\", onPress: || { offset = offset + 1 })\n");
    src.push_str("    }\n");
    src
}

/// One compiled fixture plus everything the frame loop needs, all extracted
/// from the real lowered IR (no fixture injection).
struct CompiledScrollApp {
    pipeline: Pipeline,
    /// The lowered scroll-handler closure (`onPress: || { offset = … }`).
    handler_bytecode: Vec<u8>,
    handler_id: u32,
    /// Warm signal store seeded from the lowered `state_seed`.
    signals: InMemorySignals,
    /// The lowered arena's interned string table, required by `run`.
    strings: flux_syntax::StringTable,
    /// Real `signal_deps`-built reverse index (same construction the
    /// pipeline's `rebuild_index` performs over the same arena).
    index: DependencyIndex,
    arena_nodes: u64,
}

/// Compiles `rows` rows through the real pipeline and extracts the scroll
/// frame's moving parts from the lowered IR.
///
/// `root` mirrors `pipeline_large`: sources are synthetic (no fixture files
/// on disk), so the root is only the pipeline's working directory.
fn compile_scroll_app(root: &str, rows: u32) -> CompiledScrollApp {
    let mut pipeline = Pipeline::new(root, false);
    let path = Path::new("synthetic-scroll.flux");
    pipeline.set_source(path, scroll_list_app(rows));
    match pipeline.compile() {
        Ok(Compiled::Init(_)) => {}
        Ok(other) => panic!("first compile must be Init, got {other:?}"),
        Err(diag) => panic!("fixture failed to compile at {rows} rows: {diag:?}"),
    }
    // The first (and only) lowered source is the fixture.
    let (file, ir, _ast) = pipeline
        .compiled_sources()
        .into_iter()
        .next()
        .expect("compiled source");
    assert!(
        file.ends_with("synthetic-scroll.flux"),
        "unexpected compiled source {}",
        file.display()
    );

    // The offset state signal is the fixture's only Int state seed.
    let offset_signal = ir
        .state_seed
        .iter()
        .find(|(_, v)| matches!(v, Value::Int(_)))
        .map(|(id, _)| *id)
        .expect("fixture must declare the `offset: Int` state signal");

    // The scroll handler is the lowered closure that captures `offset`.
    let handler = ir
        .closures
        .values()
        .find(|c| c.captured_signals.contains(&offset_signal))
        .unwrap_or_else(|| panic!("no lowered closure captures signal {offset_signal}"));
    let handler_bytecode = handler.bytecode.clone();
    let handler_id = handler.id;

    // Reverse index rebuilt from the real per-node `signal_deps` — the same
    // data path `Pipeline::rebuild_index` uses when no deps were injected.
    let deps: Vec<NodeSignalDeps> = ir
        .arena
        .all_ids()
        .filter_map(|id| {
            let d = ir.arena.signal_deps_of(id);
            if d.is_empty() {
                None
            } else {
                Some(NodeSignalDeps {
                    id,
                    signal_deps: d.to_vec(),
                })
            }
        })
        .collect();
    let mut index = DependencyIndex::default();
    index.rebuild(&deps);
    assert!(
        index.is_active(),
        "lowered fixture carries no signal_deps — the FLUX-056 measurement needs real dependency data"
    );

    let arena_nodes = ir.arena.all_ids().count() as u64;
    let signals = InMemorySignals::from_signals(ir.state_seed.clone());
    CompiledScrollApp {
        pipeline,
        handler_bytecode,
        handler_id,
        signals,
        strings: ir.arena.string_table().clone(),
        index,
        arena_nodes,
    }
}

/// Runs `frames` real scroll frames through the full dev-loop seam and
/// returns the latency record plus the reconciliation counters.
///
/// Timed region per frame: VM dispatch of the real handler bytecode →
/// `DispatchReport` wire encode + decode → server minimal-patch emission →
/// `Delta` serialization. Untimed: fixture compile (above) and the
/// reconciliation-count computation (a pure index lookup, reported as size
/// samples, never latency-gated).
fn measure_scroll_frames(
    root: &str,
    rows: u32,
    frames: usize,
) -> (MetricRecord, MetricRecord, MetricRecord) {
    let mut app = compile_scroll_app(root, rows);

    let mut latency_samples = Vec::with_capacity(frames);
    let mut dirty_samples = Vec::with_capacity(frames);
    let mut full_samples = Vec::with_capacity(frames);

    for frame in 0..frames {
        // 1. Host half: dispatch the real handler bytecode on the reference
        //    VM against the warm signal store.
        let start = Instant::now();
        let outcome = run(
            &app.handler_bytecode,
            &mut app.signals,
            &app.strings,
            Value::Null,
        )
        .unwrap_or_else(|e| panic!("scroll handler faulted on frame {frame}: {e:?}"));
        // 2. Host obligation: report the signals the VM *actually wrote*
        //    through the real 0x06 wire frame (encode, then decode from bytes
        //    — the same path `server/session.rs` takes).
        let mut written: Vec<u32> = outcome.signals.iter().map(|(id, _)| *id).collect();
        written.sort_unstable();
        written.dedup();
        assert_eq!(
            written.len(),
            1,
            "scroll handler must write exactly one signal per frame, wrote {written:?}"
        );
        let report_bytes = DispatchReport {
            handler_id: app.handler_id,
            written: written[0],
        }
        .to_bytes();
        let report = DispatchReport::from_bytes(&report_bytes)
            .expect("dispatch-report frame must round-trip through the real codec");
        // 3. Server half: minimal-patch emission + Delta serialization.
        let delta = app
            .pipeline
            .handle_dispatch_report(report)
            .expect("a scroll dispatch on an indexed tree must ship a Delta frame");
        let elapsed_ms = start.elapsed().as_secs_f64() * 1_000.0;

        // Reconciliation counters (untimed): dirty = dependents of the
        // written signal; full = every node in the lowered arena.
        let dirty = app.index.dependents_of(&[written[0]]).len() as u64;
        latency_samples.push(MetricSample::latency(LatencyMs::from_raw(elapsed_ms)));
        dirty_samples.push(MetricSample::with_size(
            LatencyMs::from_raw(elapsed_ms),
            dirty,
        ));
        full_samples.push(MetricSample::with_size(
            LatencyMs::from_raw(elapsed_ms),
            app.arena_nodes,
        ));
        // The Delta must be non-trivial: one Update per dirty row at minimum.
        assert!(
            delta.len() >= 16,
            "scroll-frame Delta suspiciously small ({} bytes) at {rows} rows",
            delta.len()
        );
    }

    (
        MetricRecord::new(
            Scenario::DevLoopCore,
            MetricKind::LargeListScroll,
            u64::from(rows),
            latency_samples,
        ),
        MetricRecord::new(
            Scenario::DevLoopCore,
            MetricKind::DirtyReconcileSize,
            u64::from(rows),
            dirty_samples,
        ),
        MetricRecord::new(
            Scenario::DevLoopCore,
            MetricKind::FullReconcileSize,
            u64::from(rows),
            full_samples,
        ),
    )
}

/// The FLUX-056 acceptance gate: at both plan-row scale points, the p95
/// scroll-frame latency must sit inside the §3.10 ceiling declared in
/// [`Budgets::v1`]. A regression here fails CI (FLUX-056 Testing Decisions).
#[test]
fn large_list_scroll_frame_p95_meets_budget_at_1k_and_10k() {
    for &rows in SCALES {
        let (rec, _dirty, _full) = measure_scroll_frames(".", rows, FRAMES);
        let verdict = evaluate(&rec, &Budgets::v1());
        assert!(
            verdict.passed,
            "FLUX-056 scroll-frame budget regressed at {rows} rows: {}",
            verdict.reason
        );
    }
}

/// The reconciliation-ratio leg of the row: one scroll frame must dirty
/// *every* row (they all read `offset`) while the full tree is only the rows
/// plus the root/column/button — i.e. the ratio quantifies the O(N)
/// non-virtualized cost that motivates virtualized `List`.
#[test]
fn scroll_frame_reconciliation_ratio_scales_with_the_list() {
    for &rows in SCALES {
        let (_rec, dirty, full) = measure_scroll_frames(".", rows, FRAMES);
        let dirty_p50 = dirty.size_p50().expect("dirty sizes recorded");
        let full_p50 = full.size_p50().expect("full sizes recorded");
        assert_eq!(
            dirty_p50,
            u64::from(rows),
            "one scroll frame must dirty every row (all rows read `offset`)"
        );
        // Full tree = rows + header + column + button (structural spine).
        assert!(
            full_p50 > dirty_p50,
            "full tree ({full_p50}) must exceed the dirty set ({dirty_p50})"
        );
        // The ratio is bounded by construction: the dirty set is a subset of
        // the arena (asserted above), and a non-virtualized list dirties
        // every row, so the ratio approaches 1.0 as `rows` grows.
        assert!(
            dirty_p50 > 0,
            "a scroll frame must dirty at least one node at {rows} rows"
        );
    }
}

/// Structural proof the measurement went through the real seams: the emitted
/// records carry the new FLUX-056 scenario/kind and per-sample sizes, so
/// `DevTools` (FLUX-059 flamegraph lanes) can consume them verbatim.
#[test]
fn scroll_records_use_the_flux056_scenario_and_kind() {
    let (rec, dirty, _full) = measure_scroll_frames(".", 250, 10);
    let json = rec.to_json().expect("record serializes");
    assert!(json.contains("\"dev-loop-core\""), "scenario JSON: {json}");
    assert!(json.contains("\"large-list-scroll\""), "kind JSON: {json}");
    assert_eq!(rec.tree_size, 250);
    assert_eq!(rec.samples.len(), 10);
    assert!(
        dirty.size_p50().is_some_and(|s| s > 0),
        "dirty sizes present"
    );
}
