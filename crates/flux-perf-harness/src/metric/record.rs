//! The aggregated metric record: one `(scenario, kind)` pair with its raw
//! samples and the percentiles derived on demand.

use serde::{Deserialize, Serialize};

use crate::metric::kind::MetricKind;
use crate::metric::latency::LatencyMs;
use crate::metric::sample::MetricSample;
use crate::metric::scenario::Scenario;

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
        percentile(&self.samples, 500)
    }

    /// The p95 latency. `None` when there are no samples.
    #[must_use]
    pub fn p95(&self) -> Option<LatencyMs> {
        percentile(&self.samples, 950)
    }

    /// The p99 latency (FLUX-073 headline tail number). `None` when empty.
    #[must_use]
    pub fn p99(&self) -> Option<LatencyMs> {
        percentile(&self.samples, 990)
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
        percentile_values(&sizes, 500)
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
/// `None` for an empty input. The quantile is expressed in thousandths
/// (`500` = p50, `950` = p95, `990` = p99) so the rank math is exact.
fn percentile(samples: &[MetricSample], milli_quantile: u64) -> Option<LatencyMs> {
    if samples.is_empty() {
        return None;
    }
    let mut vals: Vec<f64> = samples.iter().map(|s| s.latency.as_f64()).collect();
    vals.sort_by(|a, b| a.partial_cmp(b).expect("LatencyMs forbids NaN"));
    Some(LatencyMs::from_raw(nearest_rank(&vals, milli_quantile)))
}

/// Returns the `quantile` percentile of raw `u64` values (nearest-rank), with
/// the quantile in thousandths (see [`percentile`]).
fn percentile_values(values: &[u64], milli_quantile: u64) -> Option<u64> {
    if values.is_empty() {
        return None;
    }
    let mut vals = values.to_vec();
    vals.sort_unstable();
    Some(nearest_rank(&vals, milli_quantile))
}

/// Nearest-rank percentile over an ascending slice: rank
/// `ceil(milli_quantile * n / 1000)`, clamped to `1..=n`, 0-based index.
///
/// The quantile arrives as integer thousandths (p50 → 500, p95 → 950,
/// p99 → 990), so the rank is integer math — no float→usize conversion that
/// could lose precision for a large sample set.
fn nearest_rank<T: Copy>(sorted: &[T], milli_quantile: u64) -> T {
    debug_assert!(!sorted.is_empty());
    let n = sorted.len();
    let n = u64::try_from(n).unwrap_or(u64::MAX);
    let rank = (milli_quantile * n).div_ceil(1000);
    // rank is in 1..=n; clamp to a valid 0-based index (saturating the usize
    // widening for an impossible > usize::MAX rank).
    let idx = usize::try_from(rank.max(1)).unwrap_or(usize::MAX);
    sorted[(idx - 1).min(usize::try_from(n).unwrap_or(usize::MAX) - 1)]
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
        // 1..=10 sorted; p50 -> rank ceil(500*10/1000)=5 -> idx 4 -> value 5.
        let v: Vec<u64> = (1..=10).collect();
        assert_eq!(nearest_rank(&v, 500), 5);
        // p95 -> rank ceil(950*10/1000)=10 -> idx 9 -> value 10.
        assert_eq!(nearest_rank(&v, 950), 10);
        // p50 of odd-length list: 1..=7 -> rank ceil(3500/1000)=4 -> idx 3 -> value 4.
        let odd: Vec<u64> = (1..=7).collect();
        assert_eq!(nearest_rank(&odd, 500), 4);
    }

    #[test]
    fn record_derives_p50_p95_mean() {
        let rec = MetricRecord::new(
            Scenario::IosImperativeDev,
            MetricKind::NodeMutation,
            50,
            latencies(&[1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0]),
        );
        assert_eq!(rec.p50().map(LatencyMs::as_f64), Some(5.0));
        assert_eq!(rec.p95().map(LatencyMs::as_f64), Some(10.0));
        assert_eq!(rec.mean().map(LatencyMs::as_f64), Some(5.5));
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
