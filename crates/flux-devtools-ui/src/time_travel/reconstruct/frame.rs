//! The view-frame model of the reconstructed component tree (FLUX-088 split
//! of `time_travel/reconstruct.rs`).
//!
//! A native view node in the live component tree the scrubber rebuilds: it
//! carries enough to restore the parent/child hierarchy on the DevTools side
//! without the host re-shipping structure.

use flux_ir_serde::Rect;
use flux_syntax::NodeId;

/// A fully reconstructed DevTools state snapshot.
///
/// Produced by replaying telemetry events from a base snapshot (ADR-0042
/// §2). It is the model the gpui views render when scrubbing the timeline.
/// A native view node in the live component tree.
///
/// Carries enough to rebuild the parent/child hierarchy on the DevTools side:
/// the node id, its parent's id, the optional layout [`Rect`] (the host may
/// know the node exists but be unable to measure geometry — see ADR-0048), and
/// the component name the host resolved for the node (so the tree shows
/// human-readable component labels instead of bare node ids).
#[derive(Clone, Debug, PartialEq)]
pub struct ViewFrame {
    /// IR node backing the native view.
    pub node_id: NodeId,
    /// Parent IR node id (`0` for the tree root).
    pub parent_id: NodeId,
    /// Layout rectangle, or `None` when the host cannot measure it.
    pub frame: Option<Rect>,
    /// Resolved component name (e.g. `Column`, `Button`), if the host reported
    /// one. `None` for nodes whose name the host did not transmit.
    ///
    /// Stored as `Arc<str>` so cloning a `ViewFrame` (which the component-tree
    /// view does three times per render) is a refcount bump, not a heap
    /// allocation + byte copy. The audit flagged the per-render clone churn
    /// here; this halves it (the remaining `Option<Rect>` is `Copy`).
    pub component_name: Option<std::sync::Arc<str>>,
}
