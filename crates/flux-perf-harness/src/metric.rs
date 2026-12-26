//! The shared metric schema emitted by the render-perf harness (PRD-J).
//!
//! Both host adapters (Android JVM host, iOS `FluxUIKit` reconciler) and both
//! execution paths (dev VM, release codegen) feed this same schema, so `DevTools`
//! timeline/flamegraph (PRD-P) can later consume the same records. The schema is
//! stable and parseable (JSON) — not stdout prose — per PRD-J Implementation
//! Decisions.
//!
//! No new opcodes or wire fields are introduced by this crate (PRD-J is
//! measurement + a decision, not a protocol change).

use serde::{Deserialize, Serialize};
use std::fmt;

/// A non-negative, finite latency in milliseconds.
///
/// Wrapped so the percentile math and JSON shape stay in one place and so a
/// negative, `NaN` or `±inf` value cannot silently enter a record. The
/// `Serialize`/`Deserialize` impls are hand-written rather than derived so a
/// hostile or buggy JSON payload cannot smuggle one in past the constructor
/// (the previous `#[derive(Deserialize)]` bypassed every check).
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub struct LatencyMs(f64);

/// Error returned by [`LatencyMs::try_from_raw`] when `value` is not a
/// non-negative finite number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LatencyError;

impl fmt::Display for LatencyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("latency must be a non-negative, finite number")
    }
}

impl std::error::Error for LatencyError {}

impl LatencyMs {
    /// The raw value, panicking only on a value that is not a non-negative
    /// finite number. Prefer [`LatencyMs::try_from_raw`] in any code path
    /// that consumes untrusted input (JSON, wire, or fixtures); the panic
    /// form is retained for the harness's own measurement loop, where a bad
    /// value is a programming error we want to catch immediately.
    ///
    /// # Panics
    ///
    /// Panics when `value` is `NaN`, infinite, or negative.
    #[must_use]
    pub fn from_raw(value: f64) -> Self {
        Self::try_from_raw(value).expect("LatencyMs::from_raw called with invalid value")
    }

    /// Validating constructor: returns an error instead of panicking on
    /// `NaN`, `±inf`, or a negative value.
    ///
    /// # Errors
    ///
    /// Returns [`LatencyError`] when `value` is not a non-negative finite
    /// number.
    pub fn try_from_raw(value: f64) -> Result<Self, LatencyError> {
        if value.is_finite() && value >= 0.0 {
            Ok(Self(value))
        } else {
            Err(LatencyError)
        }
    }

    /// The raw milliseconds.
    #[must_use]
    pub fn as_f64(self) -> f64 {
        self.0
    }
}

impl Serialize for LatencyMs {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_f64(self.0)
    }
}

impl<'de> Deserialize<'de> for LatencyMs {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let v = f64::deserialize(deserializer)?;
        LatencyMs::try_from_raw(v).map_err(serde::de::Error::custom)
    }
}

impl fmt::Display for LatencyMs {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:.3}ms", self.0)
    }
}

/// A single named measurement taken by the harness.
///
/// `latency` is always present (the dominant signal for the §3.10 budgets).
/// `size` is optional and carries a structural count when the measurement is
/// about *work done* rather than time — e.g. dirty-subset reconciliation node
/// count vs full-tree node count (user story 2).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct MetricSample {
    /// Wall-clock latency for this sample.
    pub latency: LatencyMs,
    /// Optional structural size (node count, byte count) for this sample.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
}

impl MetricSample {
    /// A pure latency sample.
    #[must_use]
    pub fn latency(latency: LatencyMs) -> Self {
        Self {
            latency,
            size: None,
        }
    }

    /// A latency sample that also carries a structural size.
    #[must_use]
    pub fn with_size(latency: LatencyMs, size: u64) -> Self {
        Self {
            latency,
            size: Some(size),
        }
    }
}

/// Which rendering tier / host / execution path a record was captured against.
///
/// This is the axis the ADR-0048 decision turns on: it lets the harness compare
/// the imperative iOS `FluxUIKit` reconciler against a declarative `SwiftUI`
/// prototype, and the dev VM path against the release codegen path, within one
/// comparable schema.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Scenario {
    /// iOS, current imperative `FluxUIKit` reconciler, dev VM path.
    IosImperativeDev,
    /// iOS, declarative `SwiftUI` prototype (feature-flagged), dev VM path.
    IosDeclarativeDev,
    /// iOS, release codegen path.
    IosRelease,
    /// Android, declarative `ShadowTreeRenderer` + `DirtyReconciler`, dev VM path.
    AndroidDeclarativeDev,
    /// Android, release codegen path.
    AndroidRelease,
    /// **FLUX-073:** the loopback harness — a real dev server plus a headless
    /// WebSocket client on `127.0.0.1`, exercising the full `notify` → compile →
    /// wire → apply path with no native device. The honest baseline to tighten
    /// against until a physical-device runner exists (then add `IosLanE2e` /
    /// `AndroidLanE2e` scenarios).
    LoopbackE2e,
    /// **FLUX-056:** the dev-loop frame core, measured in-process with no
    /// transport or device: reference-VM dispatch of a real lowered handler →
    /// `DispatchReport` wire frame → server minimal-patch emission → `Delta`
    /// serialization. This is the honest server-side baseline for one scroll
    /// frame on a large list until a device runner exists; the on-device
    /// tiers add view mutation, layout and raster on top of it.
    DevLoopCore,
}

/// A kind of measurement, mirroring PRD-J's instrumented signals.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum MetricKind {
    /// Native view mutation latency (the core §3.10 "< 3ms" budget).
    NodeMutation,
    /// Dirty-subset reconciliation size (nodes touched), separate from full tree.
    DirtyReconcileSize,
    /// Full-tree reconciliation size (nodes touched) — for the dirty/full ratio.
    FullReconcileSize,
    /// WebSocket patch round-trip (server → host → applied) latency.
    PatchRoundTrip,
    /// VM dispatch latency for one handler invocation.
    VmDispatch,
    /// Dev-session cold start: attach → first rendered frame.
    DevColdStart,
    /// Release cold start: process launch → first rendered frame.
    ReleaseColdStart,
    /// **FLUX-073:** loopback save→photon end-to-end latency — `notify` event
    /// to a host applying the final patch, measured on a real dev server plus a
    /// headless loopback WebSocket client (no device). The headline "does hot
    /// reload feel instant?" number from the spec's `Save → pixels` budget.
    SaveToPhoton,
    /// **FLUX-056:** one large-list scroll frame — VM dispatch of the real
    /// lowered scroll handler + `DispatchReport` + server minimal-patch diff +
    /// `Delta` serialization, measured at the 1k/10k-row scale points on the
    /// expanded (non-virtualized) list tree. The scroll-frame budget this
    /// kind gates lives in [`crate::gate::Budgets::v1`].
    LargeListScroll,
}

/// A complete, aggregated performance record for one `(scenario, kind)` pair.
///
/// Built from a fixed warm fixture tree (PRD-J Testing Decisions: not flaky —
/// report p50/p95, not a single sample). `samples` is retained so the raw data
/// is auditable; the percentiles are derived on demand.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MetricRecord {
    /// The rendering tier / host / execution path this record describes.
    pub scenario: Scenario,
    /// The kind of measurement.
    pub kind: MetricKind,
    /// Tree size the measurement was taken against (node count), for context.
    pub tree_size: u64,
    /// Raw samples (latencies, optional sizes) this record aggregates.
    pub samples: Vec<MetricSample>,
}

impl MetricRecord {
    /// Builds a record from its parts.
    #[must_use]
    pub fn new(
        scenario: Scenario,
        kind: MetricKind,
        tree_size: u64,
        samples: Vec<MetricSample>,
    ) -> Self {
        Self {
            scenario,
            kind,
            tree_size,
            samples,
        }
    }

    /// The p50 latency (median). `None` when there are no samples.
    #[must_use]
    pub fn p50(&self) -> Option<LatencyMs> {
        percentile(&self.samples, 0.50)
    }

    /// The p95 latency. `None` when there are no samples.
    #[must_use]
    pub fn p95(&self) -> Option<LatencyMs> {
        percentile(&self.samples, 0.95)
    }

    /// The p99 latency (FLUX-073 headline tail number). `None` when empty.
    #[must_use]
    pub fn p99(&self) -> Option<LatencyMs> {
        percentile(&self.samples, 0.99)
    }

    /// The mean latency. `None` when there are no samples.
    ///
    /// The sample count widens through `u32` (exact in `f64`'s 52-bit
    /// mantissa) instead of an `as` cast; a sample set beyond `u32::MAX`
    /// saturates rather than silently rounding.
    #[must_use]
    pub fn mean(&self) -> Option<LatencyMs> {
        if self.samples.is_empty() {
            return None;
        }
        let sum: f64 = self.samples.iter().map(|s| s.latency.as_f64()).sum();
        let count = f64::from(u32::try_from(self.samples.len()).unwrap_or(u32::MAX));
        Some(LatencyMs::from_raw(sum / count))
    }

    /// The p50 structural size, if any sample carried one.
    #[must_use]
    pub fn size_p50(&self) -> Option<u64> {
        let sizes: Vec<u64> = self.samples.iter().filter_map(|s| s.size).collect();
        percentile_values(&sizes, 0.50)
    }

    /// Serializes to a stable JSON document (PRD-J: "stable, parseable metric
    /// record ... not just stdout").
    ///
    /// # Errors
    /// Returns a [`serde_json::Error`] only if the record contains a non-finite
    /// value, which the type system already forbids.
    pub fn to_json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string(self)
    }

    /// Parses a record from JSON. See [`to_json`](Self::to_json).
    ///
    /// # Errors
    /// Returns a [`serde_json::Error`] if the document is malformed or missing
    /// required fields.
    pub fn from_json(input: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(input)
    }

    /// Compares two records for equality, tolerating sub-nanosecond floating-
    /// point drift in latencies introduced by JSON round-tripping
    /// (`serde_json` may serialize `0.418` as `0.41800000000000004` and parse
    /// it back as a different f64 bit-pattern).
    ///
    /// All non-latency fields use exact equality.
    #[must_use]
    pub fn approx_eq(&self, other: &Self) -> bool {
        const EPSILON: f64 = 1e-9;
        self.scenario == other.scenario
            && self.kind == other.kind
            && self.tree_size == other.tree_size
            && self.samples.len() == other.samples.len()
            && self.samples.iter().zip(&other.samples).all(|(a, b)| {
                (a.latency.as_f64() - b.latency.as_f64()).abs() < EPSILON && a.size == b.size
            })
    }
}

/// Returns the `quantile` percentile of the sample latencies (nearest-rank), or
/// `None` for an empty input.
fn percentile(samples: &[MetricSample], quantile: f64) -> Option<LatencyMs> {
    if samples.is_empty() {
        return None;
    }
    let mut vals: Vec<f64> = samples.iter().map(|s| s.latency.as_f64()).collect();
    vals.sort_by(|a, b| a.partial_cmp(b).expect("LatencyMs forbids NaN"));
    Some(LatencyMs::from_raw(nearest_rank(&vals, quantile)))
}

/// Returns the `quantile` percentile of raw `u64` values (nearest-rank).
fn percentile_values(values: &[u64], quantile: f64) -> Option<u64> {
    if values.is_empty() {
        return None;
    }
    let mut vals = values.to_vec();
    vals.sort_unstable();
    Some(nearest_rank(&vals, quantile))
}

/// Nearest-rank percentile: index `ceil(q * n) - 1`, clamped to the last
/// element. Works for any `Ord` numeric slice.
fn nearest_rank<T: Copy + PartialOrd>(sorted: &[T], quantile: f64) -> T {
    debug_assert!(!sorted.is_empty());
    let n = sorted.len();
    let rank = (quantile * n as f64).ceil() as usize;
    // rank is in 1..=n; clamp to valid 0-based index.
    let idx = rank.saturating_sub(1).min(n - 1);
    sorted[idx]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn latencies(xs: &[f64]) -> Vec<MetricSample> {
        xs.iter()
            .map(|x| MetricSample::latency(LatencyMs::from_raw(*x)))
            .collect()
    }

    #[test]
    fn percentile_nearest_rank_is_correct() {
        // 1..=10 sorted; p50 -> rank ceil(0.5*10)=5 -> idx 4 -> value 5.
        let v: Vec<u64> = (1..=10).collect();
        assert_eq!(nearest_rank(&v, 0.50), 5);
        // p95 -> rank ceil(9.5)=10 -> idx 9 -> value 10.
        assert_eq!(nearest_rank(&v, 0.95), 10);
        // p50 of odd-length list: 1..=7 -> rank ceil(3.5)=4 -> idx 3 -> value 4.
        let odd: Vec<u64> = (1..=7).collect();
        assert_eq!(nearest_rank(&odd, 0.50), 4);
    }

    #[test]
    fn record_derives_p50_p95_mean() {
        let rec = MetricRecord::new(
            Scenario::IosImperativeDev,
            MetricKind::NodeMutation,
            50,
            latencies(&[1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0]),
        );
        assert_eq!(rec.p50().map(|l| l.as_f64()), Some(5.0));
        assert_eq!(rec.p95().map(|l| l.as_f64()), Some(10.0));
        assert_eq!(rec.mean().map(|l| l.as_f64()), Some(5.5));
    }

    #[test]
    fn empty_record_has_no_percentiles() {
        let rec = MetricRecord::new(
            Scenario::AndroidDeclarativeDev,
            MetricKind::VmDispatch,
            0,
            Vec::new(),
        );
        assert_eq!(rec.p50(), None);
        assert_eq!(rec.p95(), None);
        assert_eq!(rec.mean(), None);
    }

    #[test]
    fn size_percentile_uses_only_sized_samples() {
        let mut samples = latencies(&[1.0, 2.0, 3.0]);
        samples[1] = MetricSample::with_size(LatencyMs::from_raw(2.0), 42);
        let rec = MetricRecord::new(
            Scenario::IosDeclarativeDev,
            MetricKind::DirtyReconcileSize,
            50,
            samples,
        );
        // Only one sample carried a size -> p50 of that one value.
        assert_eq!(rec.size_p50(), Some(42));
    }

    #[test]
    fn json_round_trips() {
        let rec = MetricRecord::new(
            Scenario::IosRelease,
            MetricKind::PatchRoundTrip,
            50,
            vec![
                MetricSample::latency(LatencyMs::from_raw(1.2)),
                MetricSample::with_size(LatencyMs::from_raw(0.8), 7),
            ],
        );
        let json = rec.to_json().expect("serialize");
        let back = MetricRecord::from_json(&json).expect("parse");
        assert_eq!(rec, back);
        // Scenario/kind are kebab-case in JSON (stable, parseable shape).
        assert!(json.contains("\"ios-release\""));
        assert!(json.contains("\"patch-round-trip\""));
    }
}
