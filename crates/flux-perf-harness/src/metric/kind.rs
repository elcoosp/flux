//! The kind of measurement a record carries, mirroring PRD-J's signals.

use serde::{Deserialize, Serialize};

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
