//! The ADR-0048 decision + recorded-verdict commands for `ci_ondevice`.
//!
//! Split out of the former single-file example (FLUX-088): this module owns
//! the FLUX-065 verdict surface — evaluating the Phase-2 decision over a
//! collection, persisting it as a [`RecordedVerdict`] artifact
//! (`--write-verdict`), and the fail-closed replay (`--verify-verdict`) that
//! re-derives the decision from the artifact's embedded legs and exits
//! non-zero on any drift (RED-ON-REVERT applied to the decision itself).

use std::fs;
use std::process::ExitCode;

use flux_perf_harness::adr48::adr48_report;
use flux_perf_harness::adr48::recorded::RecordedVerdict;
use flux_perf_harness::metric::MetricRecord;

/// Evaluates the ADR-0048 Phase-2 decision over the collection and prints the
/// recorded verdict. Returns `false` when the collection is partial (a leg is
/// missing) or the legs are malformed — a recorded *decision* itself (either
/// variant) is a success.
pub(crate) fn run_adr48_decision(records: &[MetricRecord]) -> bool {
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
pub(crate) fn write_adr48_verdict(records: &[MetricRecord], path: &str) -> bool {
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
pub(crate) fn verify_adr48_verdict(path: &str) -> bool {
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

/// The replay mode consumes only the artifact: the embedded legs ARE the
/// records, so no collection file is required.
pub(crate) fn run_verify_only(path: &str) -> ExitCode {
    if verify_adr48_verdict(path) {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
