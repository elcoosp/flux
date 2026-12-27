//! One measured sample: a latency plus an optional structural size.

use serde::{Deserialize, Serialize};

use crate::metric::latency::LatencyMs;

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
