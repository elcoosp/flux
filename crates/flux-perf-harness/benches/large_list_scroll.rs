//! Plain bench: LANE-H large-list scroll frame (FLUX-056).
//!
//! This is the CI-telemetry artifact for the scroll-frame leg of FLUX-056
//! ("add a 1k/10k-item … scroll benchmark to `flux-perf-harness` … Measures
//! scroll-frame latency + reconciliation ratio"). It drives the *real*
//! dev-loop seam in-process — reference-VM dispatch of the lowered scroll
//! handler → `DispatchReport` wire frame → server minimal-patch emission →
//! `Delta` serialization — over the 1k and 10k row scale points, and prints
//! p50 / p95 / p99 plus a JSON [`MetricRecord`] per (scale, record) so a
//! dashboard or the `DevTools` flamegraph can consume it verbatim.
//!
//! Like `save_photon.rs` this is deliberately a `harness = false` binary
//! rather than a criterion timing loop: the meaningful signal is the
//! *distribution* over N independent scroll frames, not an inner-loop
//! average. The hard budget gate is enforced by
//! `tests/large_list_scroll_gate.rs` against [`Budgets::v1`]; this bench
//! only records.

use std::fmt::Write as _;
use std::path::Path;
use std::time::Instant;

use flux_devserver::{Compiled, DependencyIndex, DispatchReport, NodeSignalDeps, Pipeline};
use flux_perf_harness::{
    Budgets, LatencyMs, MetricKind, MetricRecord, MetricSample, Scenario, evaluate,
};
use flux_syntax::Value;
use flux_vm_ref::{InMemorySignals, run};

/// `(rows)` scale points, from the plan row ("1k/10k-item").
const SCALES: &[u32] = &[1_000, 10_000];
/// Scroll frames per scale (≥ 50 for a stable tail, per FLUX-073).
const FRAMES: usize = 60;

/// Generates the large-list scroll fixture (mirrors the gate test): every
/// row's text reads the `offset` state signal, so one scroll frame dirties
/// every row — the steady-state shape a non-virtualized large list renders.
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

struct ScrollFixture {
    pipeline: Pipeline,
    handler_bytecode: Vec<u8>,
    handler_id: u32,
    signals: InMemorySignals,
    strings: flux_syntax::StringTable,
    index: DependencyIndex,
    arena_nodes: u64,
}

fn compile_fixture(rows: u32) -> ScrollFixture {
    let mut pipeline = Pipeline::new(".", false);
    pipeline.set_source(Path::new("synthetic-scroll.flux"), scroll_list_app(rows));
    match pipeline.compile() {
        Ok(Compiled::Init(_)) => {}
        Ok(other) => panic!("first compile must be Init, got {other:?}"),
        Err(diag) => panic!("fixture failed to compile at {rows} rows: {diag:?}"),
    }
    let (_file, ir, _ast) = pipeline
        .compiled_sources()
        .into_iter()
        .next()
        .expect("compiled source");
    let offset_signal = ir
        .state_seed
        .iter()
        .find(|(_, v)| matches!(v, Value::Int(_)))
        .map(|(id, _)| *id)
        .expect("fixture must declare the `offset: Int` state signal");
    let handler = ir
        .closures
        .values()
        .find(|c| c.captured_signals.contains(&offset_signal))
        .unwrap_or_else(|| panic!("no lowered closure captures signal {offset_signal}"));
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
    assert!(index.is_active(), "fixture carries no signal_deps");
    ScrollFixture {
        handler_bytecode: handler.bytecode.clone(),
        handler_id: handler.id,
        signals: InMemorySignals::from_signals(ir.state_seed.clone()),
        strings: ir.arena.string_table().clone(),
        index,
        arena_nodes: ir.arena.all_ids().count() as u64,
        pipeline,
    }
}

/// Runs `frames` real scroll frames and returns the three records: the
/// latency gate record, plus the dirty/full reconciliation-size records.
fn measure(
    fixture: &mut ScrollFixture,
    rows: u32,
    frames: usize,
) -> (MetricRecord, MetricRecord, MetricRecord) {
    let mut latency = Vec::with_capacity(frames);
    let mut dirty_sizes = Vec::with_capacity(frames);
    let mut full_sizes = Vec::with_capacity(frames);

    for frame in 0..frames {
        let start = Instant::now();
        let outcome = run(
            &fixture.handler_bytecode,
            &mut fixture.signals,
            &fixture.strings,
            Value::Null,
        )
        .unwrap_or_else(|e| panic!("scroll handler faulted on frame {frame}: {e:?}"));
        let mut written: Vec<u32> = outcome.signals.iter().map(|(id, _)| *id).collect();
        written.sort_unstable();
        written.dedup();
        assert_eq!(written.len(), 1, "scroll handler writes one signal");
        let report = DispatchReport::from_bytes(
            &DispatchReport {
                handler_id: fixture.handler_id,
                written: written[0],
            }
            .to_bytes(),
        )
        .expect("dispatch-report frame round-trips");
        let delta = fixture
            .pipeline
            .handle_dispatch_report(report)
            .expect("indexed tree must ship a Delta frame");
        let elapsed_ms = start.elapsed().as_secs_f64() * 1_000.0;
        assert!(delta.len() >= 16, "delta implausibly small");
        let dirty = fixture.index.dependents_of(&[written[0]]).len() as u64;
        latency.push(MetricSample::latency(LatencyMs::from_raw(elapsed_ms)));
        dirty_sizes.push(MetricSample::with_size(
            LatencyMs::from_raw(elapsed_ms),
            dirty,
        ));
        full_sizes.push(MetricSample::with_size(
            LatencyMs::from_raw(elapsed_ms),
            fixture.arena_nodes,
        ));
    }

    (
        MetricRecord::new(
            Scenario::DevLoopCore,
            MetricKind::LargeListScroll,
            u64::from(rows),
            latency,
        ),
        MetricRecord::new(
            Scenario::DevLoopCore,
            MetricKind::DirtyReconcileSize,
            u64::from(rows),
            dirty_sizes,
        ),
        MetricRecord::new(
            Scenario::DevLoopCore,
            MetricKind::FullReconcileSize,
            u64::from(rows),
            full_sizes,
        ),
    )
}

/// Prints one record's percentiles and JSON artifact line.
fn emit(label: &str, rec: &MetricRecord) {
    let verdict = evaluate(rec, &Budgets::v1());
    println!(
        "{label}: n={} p50={:?} p95={:?} p99={:?} verdict(passed={}, ceiling={})",
        rec.samples.len(),
        rec.p50().map(LatencyMs::as_f64),
        rec.p95().map(LatencyMs::as_f64),
        rec.p99().map(LatencyMs::as_f64),
        verdict.passed,
        verdict.ceiling,
    );
    if let Ok(json) = rec.to_json() {
        println!("metric_record_json:{json}");
    }
}

fn main() {
    println!(
        "FLUX-056 large-list scroll bench — real dev-loop seam (vm-ref dispatch → dispatch report → minimal-patch Delta)"
    );
    for &rows in SCALES {
        let mut fixture = compile_fixture(rows);
        println!("== {rows} rows (arena nodes: {}) ==", fixture.arena_nodes);
        let (latency, dirty, full) = measure(&mut fixture, rows, FRAMES);
        let dirty_p50 = dirty.size_p50().unwrap_or(0);
        let full_p50 = full.size_p50().unwrap_or(1).max(1);
        // Per-mille, integer-only: dirty/full approaches 1.000 on a
        // non-virtualized list (every row reads the scroll offset).
        println!(
            "reconciliation ratio at {rows} rows: dirty {dirty_p50} / full {full_p50} = {}/1000",
            dirty_p50 * 1_000 / full_p50
        );
        emit(&format!("scroll-frame/{rows}"), &latency);
        emit(&format!("dirty-size/{rows}"), &dirty);
        emit(&format!("full-size/{rows}"), &full);
    }
    println!("scroll bench complete (gate enforced by tests/large_list_scroll_gate.rs)");
}
