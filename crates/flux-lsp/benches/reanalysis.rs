//! Criterion benchmark for `flux-lsp` incremental re-analysis (FLUX-029).
//!
//! Pins the FLUX-029 Testing Decision: "A 500-line fixture re-analyzes within
//! the §3.10 parse budget (criterion micro-bench)"
//! (`docs/issues/FLUX-029-lsp-incremental-didchange.md`).
//!
//! One iteration is one keystroke as the editor sends it: the real
//! `async_lsp::LanguageServer::did_change` folds an incremental range edit
//! into the document cache, then `diagnostics_with_types` runs the same
//! `parse -> type_check` pass the debounced publish task runs. The budget is
//! the two per-stage §3.6 caps for a 500-line file summed — parse < 5 ms
//! (`flux-parser` bench) + type-check < 3 ms (`flux-types` bench) — i.e. the
//! whole re-analysis a debounce burst schedules must stay under 8 ms.

use std::hint::black_box;
use std::time::Instant;

use async_lsp::LanguageServer;
use async_lsp::lsp_types::{
    DidChangeTextDocumentParams, DidOpenTextDocumentParams, Position, Range,
    TextDocumentContentChangeEvent, TextDocumentItem, Url, VersionedTextDocumentIdentifier,
};
use criterion::{Criterion, criterion_group, criterion_main};
use flux_lsp::FluxLsp;

/// Asserts `work` completes in under `budget_us` on average over a warm-up
/// plus fixed measurement window, so a regression against the §3.10 budget
/// fails CI loudly instead of silently drifting.
const WARMUP: u32 = 10;
const MEASURE: u32 = 200;

/// Re-analysis budget for the 500-line fixture: parse 5 ms + type-check 3 ms
/// (the per-stage §3.6 caps the `flux-parser` and `flux-types` benches pin).
const BUDGET_US: u128 = 8_000;

fn assert_within_budget_us<F, T>(name: &str, budget_us: u128, mut work: F)
where
    F: FnMut() -> T,
{
    // The §3.10 budgets are release-mode numbers (`cargo bench`); `cargo test`
    // builds benches with debug assertions, where timings are not comparable.
    // Only enforce under optimized builds.
    if cfg!(debug_assertions) {
        return;
    }
    for _ in 0..WARMUP {
        black_box(work());
    }
    let started = Instant::now();
    for _ in 0..MEASURE {
        black_box(work());
    }
    let avg_us = started.elapsed().as_micros() / u128::from(MEASURE);
    assert!(
        avg_us < budget_us,
        "{name} averaged {avg_us} µs, over the §3.10 budget of {budget_us} µs"
    );
}

/// Components emitted per repetition of the synthetic source below.
const LINES_PER_COMPONENT: usize = 10;

/// Builds a source file of roughly `lines` lines exercising the constructs a
/// real Flux file uses: state, interpolation, handlers, conditionals, lists.
/// Mirrors the `flux-parser` bench fixture so the budgets measure the same
/// document across the pipeline. Components use the indent-based surface
/// syntax (ADR-0029); containers such as `Column`/`when`/handler bodies keep
/// their brace syntax.
fn source_of(lines: usize) -> String {
    let repeats = lines / LINES_PER_COMPONENT;
    let mut source = String::with_capacity(lines * 40);
    for index in 0..repeats {
        source.push_str(&format!(
            "compo Screen{index}\n  \
             state count: Int = {index}\n  \
             state label: String = \"screen {index}\"\n  \
             Column(gap: 12) {{\n    \
             Text(\"{{label}}: {{count}}\")\n    \
             Button(text: \"inc\", onClick: || {{ count = count + 1 }})\n    \
             when count > 3 {{\n      Text(\"many\")\n    }}\n  }}\n\n"
        ));
    }
    source
}

/// A server with `source` already opened via the real `did_open` (no editor
/// client — the debounced publish becomes a no-op, so the benchmark drives
/// the fold synchronously like the debounce task does).
fn opened_server(source: &str) -> (FluxLsp, Url) {
    let mut server = FluxLsp::new();
    let uri: Url = "file:///bench.flux".parse().expect("fixture URI parses");
    let _ = LanguageServer::did_open(
        &mut server,
        DidOpenTextDocumentParams {
            text_document: TextDocumentItem {
                uri: uri.clone(),
                language_id: "flux".to_owned(),
                version: 1,
                text: source.to_owned(),
            },
        },
    );
    (server, uri)
}

/// One keystroke over `uri`: rename the first component in place. The range
/// and the replacement are identical every iteration, so the cached document
/// — and therefore the measured re-analysis — stays the original fixture
/// throughout the run.
fn rename_first_compo(uri: &Url) -> DidChangeTextDocumentParams {
    DidChangeTextDocumentParams {
        text_document: VersionedTextDocumentIdentifier {
            uri: uri.clone(),
            version: 2,
        },
        content_changes: vec![TextDocumentContentChangeEvent {
            // `compo Screen0` — chars 6..13 are the component name.
            range: Some(Range {
                start: Position {
                    line: 0,
                    character: 6,
                },
                end: Position {
                    line: 0,
                    character: 13,
                },
            }),
            range_length: None,
            text: "Screen0".to_owned(),
        }],
    }
}

fn reanalysis_benchmark(criterion: &mut Criterion) {
    let mut group = criterion.benchmark_group("lsp_reanalysis");
    for lines in [100usize, 500] {
        let source = source_of(lines);
        assert!(
            flux_parser::parse(&source, 0, "bench.flux").is_ok(),
            "the benchmark source must parse"
        );
        let path = std::path::Path::new("bench.flux");
        let uri: Url = "file:///bench.flux".parse().expect("fixture URI parses");
        let change = rename_first_compo(&uri);

        // Budget assertion (FLUX-029): the keystroke fold + the debounced
        // re-analysis of the 500-line fixture stays inside the §3.10 budget.
        let mut assert_server = opened_server(&source).0;
        assert_within_budget_us("lsp_reanalysis", BUDGET_US, || {
            let _ = LanguageServer::did_change(&mut assert_server, change.clone());
            black_box(assert_server.diagnostics_with_types(path, &source, true));
        });

        group.bench_function(format!("{lines}_lines"), |bencher| {
            let (mut bench_server, uri) = opened_server(&source);
            let change = rename_first_compo(&uri);
            bencher.iter(|| {
                let _ = LanguageServer::did_change(&mut bench_server, change.clone());
                black_box(bench_server.diagnostics_with_types(path, &source, true));
            });
        });
    }
    group.finish();
}

criterion_group!(benches, reanalysis_benchmark);
criterion_main!(benches);
