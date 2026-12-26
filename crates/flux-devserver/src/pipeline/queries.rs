//! Read-only queries over the last-good compilation: the release-codegen
//! inputs, the `CALL_CAP` requirements, the DevTools source map and the
//! render-perf records the flamegraph consumes.
//!
//! Split out of the former 1813-line `pipeline.rs` (FLUX-088): every method
//! here only reads pipeline state and never advances it.

use std::path::PathBuf;

use flux_ir::LoweredIr;
use flux_parser::Ast;
use flux_perf_harness::{LatencyMs, MetricKind, MetricRecord, MetricSample, Scenario};

use super::{PhaseTimings, Pipeline};

impl Pipeline {
    /// Builds the render-perf [`MetricRecord`]s captured during the most recent
    /// compile so the dev server can broadcast them to DevTools as `PerfRecord`
    /// telemetry (FLUX-059 / PRD-J).
    ///
    /// The records describe the server-side half of the spec's `Save → pixels`
    /// budget (§3.10): the full pipeline (parse + type check + lower + diff +
    /// serialize) is reported as `Scenario::LoopbackE2e` / `MetricKind::SaveToPhoton`,
    /// and the patch-serialization leg alone as `MetricKind::PatchRoundTrip`.
    /// `tree_size` is the last-good lowered arena's node count, giving the
    /// flamegraph the same tree-size axis the harness uses. Returns empty until
    /// a compile has recorded timings (i.e. before the first successful compile).
    #[must_use]
    pub fn perf_records(&self) -> Vec<MetricRecord> {
        let t = self.timings;
        if t == PhaseTimings::default() {
            return Vec::new();
        }
        // Round-21 fix: `tree_size` reported `lower_count` — the number of
        // FILES (re-)lowered in the last compile — instead of the node count
        // the flamegraph's tree-size axis documents, so the axis collapsed as
        // the FLUX-074 cache made recompiles reuse more files. Report the
        // lowered arena's node count.
        let tree_size = self
            .last_good
            .as_ref()
            .map_or(0, |ir| ir.arena.len() as u64);
        vec![
            self.save_to_photon_record(t, tree_size),
            self.patch_round_trip_record(t, tree_size),
        ]
    }

    /// The full-pipeline `SaveToPhoton` leg: parse + type check + lower + diff
    /// + serialize, timed end to end.
    fn save_to_photon_record(&self, t: PhaseTimings, tree_size: u64) -> MetricRecord {
        let total_ms =
            (t.parse + t.type_check + t.lower + t.diff + t.serialize).as_secs_f64() * 1000.0;
        MetricRecord::new(
            Scenario::LoopbackE2e,
            MetricKind::SaveToPhoton,
            tree_size,
            vec![MetricSample::latency(LatencyMs::from_raw(total_ms))],
        )
    }

    /// The patch-serialization leg alone — the per-edit hot path.
    fn patch_round_trip_record(&self, t: PhaseTimings, tree_size: u64) -> MetricRecord {
        let serialize_ms = t.serialize.as_secs_f64() * 1000.0;
        MetricRecord::new(
            Scenario::LoopbackE2e,
            MetricKind::PatchRoundTrip,
            tree_size,
            vec![MetricSample::latency(LatencyMs::from_raw(serialize_ms))],
        )
    }

    /// The capability methods the last-good tree actually requires.
    ///
    /// Enumerates every `CALL_CAP` in the compiled handler and prop-thunk
    /// bytecode (Appendix E §E.1), returning each distinct `(cap_id,
    /// method_id)` pair it needs from the host. The dev server checks this
    /// against the capabilities a connecting host advertises in its `Hello`,
    /// so a host missing a required camera/storage/router method fails the
    /// handshake with an actionable `Error` frame instead of crashing at the
    /// first `CALL_CAP` (spec §D.12.1 / §24.4).
    ///
    /// Returns an empty vector before the first successful compile.
    #[must_use]
    pub fn required_capabilities(&self) -> Vec<(u32, u16)> {
        let Some(ir) = &self.last_good else {
            return Vec::new();
        };
        let mut seen: Vec<(u32, u16)> = Vec::new();
        for closure in ir.closures.values() {
            scan_call_caps(&closure.bytecode, &mut seen);
        }
        for thunk in ir.prop_thunks.values() {
            scan_call_caps(&thunk.bytecode, &mut seen);
        }
        seen.sort_unstable();
        seen
    }

    /// One lowered program per source file from the last good compile, for the
    /// release codegen path (`flux build`).
    ///
    /// Each entry pairs a source file's path with its lowered IR and parsed AST,
    /// exactly as a downstream codegen crate needs it (see the
    /// `codegen-input-contract` ADR, which settles the `(LoweredIr, Ast)`
    /// signature). Returns an empty vector before the first successful compile.
    /// Cloning is acceptable: MLP trees are small.
    #[must_use]
    pub fn compiled_sources(&self) -> Vec<(PathBuf, LoweredIr, Ast)> {
        self.last_sources
            .iter()
            .map(|(path, ir, ast)| (path.clone(), ir.clone(), ast.clone()))
            .collect()
    }

    /// The generic instantiations the last good compile specialised, merged
    /// across every source file (roadmap Phase 1).
    ///
    /// A generic component instantiated in two different files (`Counter[Int]`
    /// in one, `Counter[Float]` in another) yields one entry per distinct
    /// instantiation, deduplicated — the release backends emit one native type
    /// per entry, so a duplicate would emit the same type twice and a missing
    /// entry would erase the type argument. Empty before the first successful
    /// compile and for programs with no generic call sites.
    #[must_use]
    pub fn monomorphizations(&self) -> Vec<flux_ir::Monomorphization> {
        self.last_good
            .as_ref()
            .map(|ir| ir.monomorphizations.clone())
            .unwrap_or_default()
    }

    /// Builds the DevTools [`SourceMap`](crate::SourceMap) from the last-good
    /// lowered IR so the
    /// debug bridge can enrich telemetry with `.flux` source spans (Phase 3).
    ///
    /// Prefers the retained last-good tree; falls back to the first
    /// compiled source; returns an empty map when nothing has compiled yet.
    #[must_use]
    pub fn devtools_source_map(&self) -> crate::debug_bridge::SourceMap {
        if let Some(ir) = &self.last_good {
            return crate::debug_bridge::SourceMap::from_lowered(ir);
        }
        self.compiled_sources()
            .into_iter()
            .next()
            .map(|(_, ir, _)| crate::debug_bridge::SourceMap::from_lowered(&ir))
            .unwrap_or_default()
    }
}

/// Scans one closure/thunk bytecode stream for `CALL_CAP` operands, pushing
/// each distinct `(cap_id, method_id)` pair into `seen`.
///
/// Layout: result_reg(u8) | cap_id(u32 LE) | method_id(u16 LE) | args_reg(u8).
fn scan_call_caps(bytecode: &[u8], seen: &mut Vec<(u32, u16)>) {
    use flux_syntax::opcode::Opcode;

    let mut ip = 0usize;
    while ip < bytecode.len() {
        let Some(op) = Opcode::from_byte(bytecode[ip]) else {
            break;
        };
        let n = op.operand_len() as usize;
        let start = ip + 1;
        let end = start + n;
        if op == Opcode::CallCap && end <= bytecode.len() {
            let cap_id = u32::from_le_bytes([
                bytecode[start + 1],
                bytecode[start + 2],
                bytecode[start + 3],
                bytecode[start + 4],
            ]);
            let method_id = u16::from_le_bytes([bytecode[start + 5], bytecode[start + 6]]);
            if !seen.contains(&(cap_id, method_id)) {
                seen.push((cap_id, method_id));
            }
        }
        if end > bytecode.len() {
            break;
        }
        ip = end;
    }
}
