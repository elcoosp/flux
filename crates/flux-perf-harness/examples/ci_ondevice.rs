//! CI entry point for the on-device render-perf harness (FLUX-066).
//!
//! Unlike `ci_run.rs` (which builds a fixed warm *demonstration* record), this
//! example is the gate over **real** measurements produced by the host adapters
//! (`runtimes/android/host` and `runtimes/ios`). The host tests
//! (`RenderPerfHarnessTest` / `RenderPerfHarnessTests`) emit one or more
//! `MetricRecord`-shaped JSON documents (the same schema `metric::MetricRecord`
//! defines); this binary reads them from a file (one JSON object per line, or a
//! JSON array) and evaluates the §3.10 budget gate over each, exiting non-zero if
//! any record's p95 exceeds its ceiling.
//!
//! With `--adr48-decision` it additionally evaluates the ADR-0048 Phase-2
//! port-or-ratify gate (FLUX-065) over the two iOS legs in the same collection
//! (`ios-imperative-dev` + `ios-declarative-dev`): the decision is *recorded*
//! with its numbers either way — both outcomes are valid closures of the
//! ADR-0048 question — while a partial collection (one leg, not the other)
//! fails closed. This is what makes the call machine-evaluable from CI
//! artifacts instead of hand-comparing uploaded JSON files.
//!
//! `--write-verdict <path>` persists that verdict as a recorded artifact
//! ([`RecordedVerdict`]): the decision, its numbers, and both legs embedded,
//! so the ADR-0048 closure (ADR text + AGENTS.md §0.2) can cite a file rather
//! than a hand-copied log line — ADR-0048 §Decision Phase 2: "Record the
//! numbers either way". `--verify-verdict <path>` is the fail-closed replay:
//! it re-evaluates the gate over the artifact's embedded legs and exits
//! non-zero if the recorded decision or any recorded number no longer follows
//! from them (the RED-ON-REVERT doctrine applied to the decision itself).
//!
//! This is what makes the per-tier numbers *verified*, not asserted: the numbers
//! come from the real reconcilers (timing `reconcileDirty` on the JVM host and on
//! a booted iOS simulator), and the hard budget gate runs here in CI.

use std::fs;
use std::process::ExitCode;

use flux_perf_harness::adr48::adr48_report;
use flux_perf_harness::adr48::recorded::RecordedVerdict;
use flux_perf_harness::gate::{Budgets, evaluate};
use flux_perf_harness::metric::{LatencyMs, MetricRecord};

/// Reads `MetricRecord` JSON from `path`. Accepts either a single JSON array of
/// records or newline-delimited JSON objects (one per line, as the host tests
/// print). Returns every record found.
fn load_records(path: &str) -> Result<Vec<MetricRecord>, String> {
    let raw = fs::read_to_string(path).map_err(|e| format!("reading {path}: {e}"))?;
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(Vec::new());
    }
    // Try a JSON array first; fall back to newline-delimited objects.
    if let Ok(records) = serde_json::from_str::<Vec<MetricRecord>>(trimmed) {
        return Ok(records);
    }
    let mut out = Vec::new();
    for line in trimmed.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        // Tolerate the host `RENDER_PERF … json={…}` print form by extracting the
        // first balanced `{…}` payload.
        let payload = if let Some(start) = line.find('{') {
            let rest = &line[start..];
            match extract_balanced(rest) {
                Some(p) => p,
                None => line.to_string(),
            }
        } else {
            line.to_string()
        };
        match serde_json::from_str::<MetricRecord>(payload.as_str()) {
            Ok(r) => out.push(r),
            Err(e) => return Err(format!("parsing record from {path}: {e}")),
        }
    }
    Ok(out)
}

/// Extracts the first balanced `{…}` substring from `s` (ignoring string content
/// so embedded braces inside JSON strings don't confuse the scan).
fn extract_balanced(s: &str) -> Option<String> {
    let bytes = s.as_bytes();
    let mut depth = 0i32;
    let mut in_str = false;
    let mut end = None;
    for (i, &b) in bytes.iter().enumerate() {
        match b {
            b'"' => in_str = !in_str,
            b'{' if !in_str => {
                depth += 1;
            }
            b'}' if !in_str => {
                depth -= 1;
                if depth == 0 {
                    end = Some(i + 1);
                    break;
                }
            }
            _ => {}
        }
    }
    end.map(|e| s[..e].to_string())
}

/// Runs the §3.10 per-record budget gate over `records`. Returns `false` when
/// any record exceeds its ceiling (or a record failed to parse earlier).
fn gate_records(records: &[MetricRecord], budgets: &Budgets) -> bool {
    let mut passed = true;
    for rec in records {
        let verdict = evaluate(rec, budgets);
        println!(
            "scenario={:?} kind={:?} tree_size={} samples={} p50={:?} p95={:?} -> {}",
            rec.scenario,
            rec.kind,
            rec.tree_size,
            rec.samples.len(),
            rec.p50().map(LatencyMs::as_f64),
            rec.p95().map(LatencyMs::as_f64),
            if verdict.passed { "PASS" } else { "FAIL" },
        );
        if !verdict.passed {
            eprintln!(
                "  BUDGET EXCEEDED: {} (observed p95 {:.3}ms, ceiling {:.3}ms)",
                verdict.reason, verdict.observed_p95, verdict.ceiling
            );
            passed = false;
        }
    }
    passed
}

/// Evaluates the ADR-0048 Phase-2 decision over the collection and prints the
/// recorded verdict. Returns `false` when the collection is partial (a leg is
/// missing) or the legs are malformed — a recorded *decision* itself (either
/// variant) is a success.
fn run_adr48_decision(records: &[MetricRecord]) -> bool {
    match adr48_report(records) {
        Ok(verdict) => {
            println!("{verdict}");
            println!("  ADR-0048 §0.1: {}", verdict.reason);
            true
        }
        Err(e) => {
            eprintln!("  ADR-0048 decision gate FAILED: {e}");
            false
        }
    }
}

/// Builds the recorded verdict from `records` and writes it to `path`
/// (FLUX-065: ADR-0048 "Record the numbers either way"). Returns `false` when
/// the evaluation or the write fails.
fn write_adr48_verdict(records: &[MetricRecord], path: &str) -> bool {
    match RecordedVerdict::evaluate(records) {
        Ok(recorded) => {
            println!("{recorded}");
            match recorded.to_json() {
                Ok(json) => match fs::write(path, json + "\n") {
                    Ok(()) => {
                        println!("  ADR48_VERDICT_WRITTEN {path}");
                        true
                    }
                    Err(e) => {
                        eprintln!("  ADR-0048 verdict write FAILED: {path}: {e}");
                        false
                    }
                },
                Err(e) => {
                    eprintln!("  ADR-0048 verdict serialization FAILED: {e}");
                    false
                }
            }
        }
        Err(e) => {
            eprintln!("  ADR-0048 verdict recording FAILED: {e}");
            false
        }
    }
}

/// Fail-closed replay of a recorded verdict (FLUX-065): re-evaluates the gate
/// over the artifact's embedded legs and exits non-zero on any drift. Returns
/// `false` when the artifact is unreadable, malformed, or fails verification.
fn verify_adr48_verdict(path: &str) -> bool {
    let raw = match fs::read_to_string(path) {
        Ok(raw) => raw,
        Err(e) => {
            eprintln!("  ADR-0048 verdict verify FAILED: reading {path}: {e}");
            return false;
        }
    };
    match RecordedVerdict::from_json(raw.trim()) {
        Ok(recorded) => match recorded.verify() {
            Ok(()) => {
                println!("{recorded}");
                println!(
                    "  ADR48_VERDICT_VERIFIED {path} {}",
                    recorded.decision.tag()
                );
                true
            }
            Err(e) => {
                eprintln!("  ADR-0048 verdict verify FAILED: {path}: {e}");
                false
            }
        },
        Err(e) => {
            eprintln!("  ADR-0048 verdict parse FAILED: {path}: {e}");
            false
        }
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let adr48 = args.iter().any(|a| a == "--adr48-decision");
    let mut write_verdict: Option<&String> = None;
    let mut verify_verdict: Option<&String> = None;
    let mut files: Vec<&String> = Vec::new();
    // Single pass: value-taking flags consume the next argv element, so a
    // verdict path can never leak into the positional record-file list.
    let mut i = 1; // skip argv[0]
    while i < args.len() {
        let a = &args[i];
        if a == "--adr48-decision" {
            // Flag with no value.
        } else if a == "--write-verdict" {
            i += 1;
            let Some(v) = args.get(i) else {
                eprintln!("--write-verdict requires a path argument");
                return ExitCode::FAILURE;
            };
            write_verdict = Some(v);
        } else if a == "--verify-verdict" {
            i += 1;
            let Some(v) = args.get(i) else {
                eprintln!("--verify-verdict requires a path argument");
                return ExitCode::FAILURE;
            };
            verify_verdict = Some(v);
        } else {
            files.push(a);
        }
        i += 1;
    }
    if write_verdict.is_some() && verify_verdict.is_some() {
        eprintln!("--write-verdict and --verify-verdict are mutually exclusive");
        return ExitCode::FAILURE;
    }

    if let Some(path) = verify_verdict {
        // The replay mode consumes only the artifact: the embedded legs ARE
        // the records, so no collection file is required.
        return if verify_adr48_verdict(path) {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        };
    }

    if files.is_empty() {
        eprintln!(
            "usage: ci_ondevice [--adr48-decision] [--write-verdict <path>] \
             [--verify-verdict <artifact>] <record.json> [<record2.json> ...]"
        );
        eprintln!("  each file holds MetricRecord JSON (array or newline-delimited).");
        return ExitCode::FAILURE;
    }

    let mut records = Vec::new();
    let mut any_failed = false;
    for path in files {
        match load_records(path) {
            Ok(mut r) => records.append(&mut r),
            Err(e) => {
                eprintln!("error: {e}");
                any_failed = true;
            }
        }
    }

    let budgets = Budgets::v1();
    if !gate_records(&records, &budgets) {
        any_failed = true;
    }
    if (adr48 || write_verdict.is_some()) && !run_adr48_decision(&records) {
        any_failed = true;
    }
    if let Some(path) = write_verdict {
        if !write_adr48_verdict(&records, path) {
            any_failed = true;
        }
    }

    if records.is_empty() {
        eprintln!("no MetricRecord documents were loaded");
        return ExitCode::FAILURE;
    }
    if any_failed {
        eprintln!("{} record(s) evaluated; gate FAILED", records.len());
        ExitCode::FAILURE
    } else {
        println!("{} record(s) evaluated; gate PASSED", records.len());
        ExitCode::SUCCESS
    }
}
