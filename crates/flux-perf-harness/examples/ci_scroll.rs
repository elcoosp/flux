//! CI entry point for the FLUX-056 large-list scroll benchmark.
//!
//! Runs the real dev-loop scroll frame — reference-VM dispatch of the lowered
//! scroll handler → `DispatchReport` wire frame → server minimal-patch
//! emission → `Delta` serialization — against the 1k-row fixture and prints
//! the [`MetricRecord`] JSON artifacts plus their §3.10 gate verdicts. This
//! is the human/CI-facing runner for the scroll leg (the hard budget gate is
//! `tests/large_list_scroll_gate.rs`; the full 1k+10k telemetry run is the
//! `large_list_scroll` bench).
//!
//! Unlike `ci_run.rs` (a fixed-warm demonstration record), the record here is
//! *measured* through the real pipeline seams, like `ci_ondevice.rs` is for
//! the on-device tiers.

use std::fmt::Write as _;
use std::path::Path;
use std::time::Instant;

use flux_devserver::{Compiled, DependencyIndex, DispatchReport, NodeSignalDeps, Pipeline};
use flux_perf_harness::{
    Budgets, LatencyMs, MetricKind, MetricRecord, MetricSample, Scenario, evaluate,
};
use flux_syntax::Value;
use flux_vm_ref::{InMemorySignals, run};

const ROWS: u32 = 1_000;
const FRAMES: usize = 40;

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

/// Everything one dev-loop scroll frame needs, extracted from the real
/// lowered IR (no fixture injection).
struct ScrollFixture {
    pipeline: Pipeline,
    handler_bytecode: Vec<u8>,
    handler_id: u32,
    signals: InMemorySignals,
    strings: flux_syntax::StringTable,
    index: DependencyIndex,
    tree_size: u64,
}

/// Compiles the fixture and extracts the frame's moving parts.
fn compile_fixture(rows: u32) -> ScrollFixture {
    let mut pipeline = Pipeline::new(".", false);
    pipeline.set_source(Path::new("synthetic-scroll.flux"), scroll_list_app(rows));
    match pipeline.compile() {
        Ok(Compiled::Init(_)) => {}
        Ok(other) => panic!("first compile must be Init, got {other:?}"),
        Err(diag) => panic!("fixture failed to compile: {diag:?}"),
    }
    let (_file, ir, _ast) = pipeline
        .compiled_sources()
        .into_iter()
        .next()
        .expect("compiled source");
    let offset = ir
        .state_seed
        .iter()
        .find(|(_, v)| matches!(v, Value::Int(_)))
        .map(|(id, _)| *id)
        .expect("fixture declares `offset: Int`");
    let handler = ir
        .closures
        .values()
        .find(|c| c.captured_signals.contains(&offset))
        .expect("scroll handler lowered");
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
    ScrollFixture {
        handler_bytecode: handler.bytecode.clone(),
        handler_id: handler.id,
        signals: InMemorySignals::from_signals(ir.state_seed.clone()),
        strings: ir.arena.string_table().clone(),
        index,
        tree_size: ir.arena.all_ids().count() as u64,
        pipeline,
    }
}

fn main() {
    let mut fixture = compile_fixture(ROWS);
    println!(
        "compiled {ROWS}-row scroll fixture ({} arena nodes, {} indexed signal→node edges)",
        fixture.tree_size,
        fixture.index.edge_count()
    );

    let mut samples = Vec::with_capacity(FRAMES);
    let mut dirty_per_frame = 0u64;
    for frame in 0..FRAMES {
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
        assert_eq!(
            written.len(),
            1,
            "scroll handler must write exactly one signal per frame, wrote {written:?}"
        );
        let report = DispatchReport::from_bytes(
            &DispatchReport {
                handler_id: fixture.handler_id,
                written: written[0],
            }
            .to_bytes(),
        )
        .expect("dispatch-report frame round-trips");
        let _delta = fixture
            .pipeline
            .handle_dispatch_report(report)
            .expect("indexed tree ships a Delta");
        let elapsed_ms = start.elapsed().as_secs_f64() * 1_000.0;
        dirty_per_frame = fixture.index.dependents_of(&[written[0]]).len() as u64;
        samples.push(MetricSample::with_size(
            LatencyMs::from_raw(elapsed_ms),
            dirty_per_frame,
        ));
    }

    let record = MetricRecord::new(
        Scenario::DevLoopCore,
        MetricKind::LargeListScroll,
        fixture.tree_size,
        samples,
    );
    let p95 = record.p95().map(LatencyMs::as_f64).unwrap_or_default();
    println!(
        "scroll frame at {ROWS} rows: n={} p50={:?} p95={p95:.3}ms dirty-per-frame={dirty_per_frame}",
        record.samples.len(),
        record.p50().map(LatencyMs::as_f64),
    );
    match record.to_json() {
        Ok(json) => println!("metric_record_json:{json}"),
        Err(e) => eprintln!("failed to serialize record: {e}"),
    }
    let verdict = evaluate(&record, &Budgets::v1());
    println!(
        "§3.10 gate: p95 {p95:.3}ms vs ceiling {:.1}ms → {}",
        verdict.ceiling,
        if verdict.passed { "PASS" } else { "FAIL" }
    );
    if !verdict.passed {
        std::process::exit(1);
    }
    println!("ci_scroll run complete");
}
