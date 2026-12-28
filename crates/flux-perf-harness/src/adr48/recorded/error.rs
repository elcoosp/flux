//! The error surface of the recorded ADR-0048 verdict artifact (FLUX-065).
//!
//! Split out of `adr48/recorded.rs` under FLUX-088 so the artifact module
//! stays under the AGENTS.md §1.2 300-line cap. Every refusal is fail-closed:
//! a recorded decision that cannot be re-derived from its own embedded legs
//! (or whose schema is unknown) must never read as a valid artifact — this is
//! the repo's RED-ON-REVERT doctrine applied to the recorded decision itself.

use thiserror::Error;

use crate::adr48::Adr48Error;
use crate::adr48::report::Adr48ReportError;

/// Why a [`RecordedVerdict`](super::RecordedVerdict) could not be built,
/// parsed, or verified.
#[derive(Debug, Error)]
pub enum RecordedVerdictError {
    /// The record collection itself is malformed — a partial collection
    /// (missing leg), a duplicated leg, or malformed legs must never be
    /// recorded as a decision (carried from [`Adr48ReportError`]).
    #[error("ADR-0048 recorded artifact not evaluable: {0}")]
    Report(#[from] Adr48ReportError),

    /// The two-leg gate refused the legs (wrong scenario/kind, different
    /// fixture trees, non-positive baseline), so no faithful artifact exists.
    #[error(transparent)]
    Decision(#[from] Adr48Error),

    /// The artifact JSON could not be parsed or serialized (malformed JSON,
    /// unknown fields, or an unknown `decision` tag — the schema is
    /// fail-closed via `deny_unknown_fields`).
    #[error("recorded verdict JSON: {0}")]
    Json(#[from] serde_json::Error),

    /// The artifact was written by a build with a different
    /// [`RECORDED_VERDICT_SCHEMA_VERSION`](super::RECORDED_VERDICT_SCHEMA_VERSION);
    /// it is rejected at deserialize time rather than silently re-interpreted.
    #[error(
        "recorded verdict schema v{found} does not match this build's v{expected} \
         — re-record the artifact"
    )]
    UnsupportedSchema {
        /// The schema version the artifact carries.
        found: u32,
        /// The schema version this build expects.
        expected: u32,
    },

    /// The recorded decision no longer follows from the artifact's embedded
    /// legs — the decision was edited without re-measuring.
    #[error(
        "recorded decision `{recorded}` does not follow from the embedded legs \
         (recomputed `{recomputed}`)"
    )]
    DecisionDrift {
        /// The decision tag as recorded in the artifact.
        recorded: String,
        /// The decision tag the gate re-derives from the embedded legs.
        recomputed: String,
    },

    /// A recorded number disagrees with the embedded legs (exact bit
    /// comparison — an epsilon would let a tampered number hide inside the
    /// tolerance).
    #[error(
        "recorded `{field}` {recorded} does not follow from the embedded legs \
         (recomputed {recomputed})"
    )]
    NumberDrift {
        /// The artifact field that drifted (`imperative_p95_ms`,
        /// `declarative_p95_ms`, or `regression_ratio`).
        field: &'static str,
        /// The number as recorded in the artifact.
        recorded: f64,
        /// The number the gate re-derives from the embedded legs.
        recomputed: f64,
    },

    /// The recorded spike-budget verdict or ceiling disagrees with the
    /// embedded legs — the artifact was produced under a different budget.
    #[error(
        "recorded spike_budget_passed={recorded} does not follow from the \
         embedded legs (recomputed {recomputed})"
    )]
    BudgetDrift {
        /// The spike-budget verdict as recorded in the artifact.
        recorded: bool,
        /// The spike-budget verdict the gate re-derives from the legs.
        recomputed: bool,
    },
}
