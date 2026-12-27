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
//!
//! Split into single-responsibility modules (FLUX-088): [`latency`] (the
//! validated millisecond wrapper), [`sample`] (one measurement),
//! [`scenario`] + [`kind`] (the two record axes) and [`record`] (the
//! aggregated record and its percentiles). This file stays the façade so
//! every `crate::metric::X` path (and the crate-root re-exports) is
//! unchanged.

pub mod kind;
pub mod latency;
pub mod record;
pub mod sample;
pub mod scenario;

pub use kind::MetricKind;
pub use latency::{LatencyError, LatencyMs};
pub use record::MetricRecord;
pub use sample::MetricSample;
pub use scenario::Scenario;
