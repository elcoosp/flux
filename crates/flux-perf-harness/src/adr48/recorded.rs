//! The recorded ADR-0048 verdict artifact (FLUX-065).
//!
//! ADR-0048 §Decision, Phase 2 (gate): *"Record the numbers either way; do
//! not leave this as a half-done TODO."* Until now the Phase-2 verdict existed
//! only as an ephemeral `ADR48_DECISION` stdout line: nothing persisted it,
//! so the port-or-ratify call could not be carried out of the CI log, and
//! nothing could later prove that a recorded decision still follows from the
//! measurements it claims to summarize.
//!
//! [`RecordedVerdict`] closes that gap. It embeds **both measured legs**
//! (the raw `ios-imperative-dev` and `ios-declarative-dev` [`MetricRecord`]s,
//! so the evidence travels with the artifact) alongside the decision the
//! gate produced, and [`RecordedVerdict::verify`] re-evaluates
//! [`adr48_decision`] over those embedded legs and fails closed on any
//! drift — a recorded decision that no longer follows from its own evidence
//! cannot pass, which is the repo's RED-ON-REVERT doctrine applied to the
//! decision itself.
//!
//! The artifact is consumed by `examples/ci_ondevice.rs`
//! (`--write-verdict` / `--verify-verdict`) and written by
//! `scripts/run-perf-harness.sh` whenever a physical-device run supplies the
//! two legs; the ADR-0048/AGENTS.md §0.2 closure then cites the artifact
//! rather than a hand-copied log line.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::adr48::report::{Adr48Legs, adr48_legs};
use crate::adr48::{Adr48Decision, Adr48ReportError, Adr48Verdict, adr48_decision};
use crate::metric::MetricRecord;

/// The current [`RecordedVerdict`] schema version. Bump on any
/// backward-incompatible field change; older artifacts are rejected at
/// deserialize time rather than silently re-interpreted.
pub const RECORDED_VERDICT_SCHEMA_VERSION: u32 = 1;

/// Why a recorded verdict could not be produced, parsed, or verified.
#[derive(Debug, thiserror::Error)]
pub enum RecordedVerdictError {
    /// The collection could not supply the two ADR-0048 legs (missing or
    /// duplicated), or the legs themselves are malformed.
    #[error(transparent)]
    Report(#[from] Adr48ReportError),
    /// The artifact's `schema_version` is not [`RECORDED_VERDICT_SCHEMA_VERSION`].
    #[error(
        "recorded verdict schema_version {found} is not supported (expected {expected}); \
         re-record from the original legs"
    )]
    UnsupportedSchema {
        /// The schema version found in the artifact.
        found: u32,
        /// The schema version this build understands.
        expected: u32,
    },
    /// The recorded decision no longer follows from the embedded legs.
    #[error(
        "recorded decision `{recorded}` does not follow from the embedded legs \
         (recomputed `{recomputed}`) — the artifact was edited or the gate changed"
    )]
    DecisionDrift {
        /// The decision tag as recorded in the artifact.
        recorded: String,
        /// The decision the embedded legs re-derive.
        recomputed: String,
    },
    /// A recorded number disagrees with the embedded legs.
    #[error(
        "recorded number drifted from the embedded legs: {field} recorded {recorded} \
         but legs recompute {recomputed}"
    )]
    NumberDrift {
        /// The drifted field's name (the artifact's JSON key).
        field: &'static str,
        /// The value as recorded in the artifact.
        recorded: f64,
        /// The value the embedded legs re-derive.
        recomputed: f64,
    },
    /// The recorded spike-budget verdict disagrees with the embedded legs.
    #[error(
        "recorded spike-budget verdict drifted: recorded passed={recorded} \
         but legs recompute passed={recomputed}"
    )]
    BudgetDrift {
        /// The verdict as recorded in the artifact.
        recorded: bool,
        /// The verdict the embedded legs re-derive.
        recomputed: bool,
    },
    /// The artifact JSON could not be produced or parsed.
    #[error(transparent)]
    Json(#[from] serde_json::Error),
}

/// The two-leg gate error surfaces as a report error (the `Decision` variant),
/// so `?` over [`adr48_decision`] inside this module keeps one error type.
impl From<crate::adr48::Adr48Error> for RecordedVerdictError {
    fn from(e: crate::adr48::Adr48Error) -> Self {
        Self::Report(Adr48ReportError::Decision(e))
    }
}

/// The ADR-0048 Phase-2 decision plus its evidence, persisted as JSON.
///
/// Fields mirror [`Adr48Verdict`] (so the recorded line and the CI line use
/// one vocabulary) and additionally embed both legs. `deny_unknown_fields`
/// keeps the schema fail-closed: a future field must bump
/// [`RECORDED_VERDICT_SCHEMA_VERSION`], not ride along silently.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecordedVerdict {
    /// The artifact schema version ([`RECORDED_VERDICT_SCHEMA_VERSION`]).
    pub schema_version: u32,
    /// The port-or-ratify decision the gate produced from the two legs.
    pub decision: Adr48Decision,
    /// The imperative baseline p95 (ms) — the single-update path.
    pub imperative_p95_ms: f64,
    /// The declarative spike p95 (ms).
    pub declarative_p95_ms: f64,
    /// `declarative_p95_ms / imperative_p95_ms` — the ratio the 10%
    /// tolerance (ADR-0048) is applied to.
    pub regression_ratio: f64,
    /// The spike's own §3.10 `< 3 ms` budget verdict (the first conjunct).
    pub spike_budget_passed: bool,
    /// The §3.10 ceiling (ms) the spike budget was checked against, recorded
    /// so an artifact produced under one budget cannot silently pass under a
    /// changed one.
    pub spike_ceiling_ms: f64,
    /// Why the decision fired (empty only when the gate passed clean).
    pub reason: String,
    /// The imperative baseline leg, embedded for auditability.
    pub imperative_leg: MetricRecord,
    /// The declarative spike leg, embedded for auditability.
    pub declarative_leg: MetricRecord,
}

impl RecordedVerdict {
    /// Evaluates the ADR-0048 Phase-2 gate over a collected record file and
    /// builds the recorded artifact from the verdict and its two legs.
    ///
    /// # Errors
    /// [`RecordedVerdictError::Report`] when the collection is partial
    /// (missing leg), duplicated, or the legs are malformed (wrong
    /// scenario/kind, different fixture trees, non-positive baseline).
    pub fn evaluate(records: &[MetricRecord]) -> Result<Self, RecordedVerdictError> {
        let legs = adr48_legs(records)?;
        let verdict = adr48_decision(legs.imperative, legs.declarative)?;
        Ok(Self::from_verdict(
            &verdict,
            legs.imperative,
            legs.declarative,
        ))
    }

    /// Builds the artifact from an already-evaluated [`Adr48Verdict`] and the
    /// two legs it was computed from.
    #[must_use]
    pub fn from_verdict(
        verdict: &Adr48Verdict,
        imperative: &MetricRecord,
        declarative: &MetricRecord,
    ) -> Self {
        Self {
            schema_version: RECORDED_VERDICT_SCHEMA_VERSION,
            decision: verdict.decision,
            imperative_p95_ms: verdict.imperative_p95_ms,
            declarative_p95_ms: verdict.declarative_p95_ms,
            regression_ratio: verdict.regression_ratio,
            spike_budget_passed: verdict.spike_budget.passed,
            spike_ceiling_ms: verdict.spike_budget.ceiling,
            reason: verdict.reason.clone(),
            imperative_leg: imperative.clone(),
            declarative_leg: declarative.clone(),
        }
    }

    /// Locates the two ADR-0048 legs inside a collected record file, so
    /// callers that already have the verdict can build the artifact without
    /// re-scanning. (Convenience over [`crate::adr48::adr48_report`].)
    ///
    /// # Errors
    /// [`Adr48ReportError`] under the same conditions as
    /// [`crate::adr48::adr48_report`].
    pub fn legs(records: &[MetricRecord]) -> Result<Adr48Legs<'_>, Adr48ReportError> {
        adr48_legs(records)
    }

    /// Serializes the artifact to its canonical JSON form.
    ///
    /// # Errors
    /// [`serde_json::Error`] when serialization fails (cannot happen for a
    /// well-formed artifact; kept fallible for the file-writing callers).
    pub fn to_json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string(self)
    }

    /// Parses the artifact from JSON, rejecting unknown fields and unknown
    /// schema versions.
    ///
    /// # Errors
    /// [`RecordedVerdictError::Json`] on malformed JSON, unknown fields, or
    /// unknown `decision` tags; [`RecordedVerdictError::UnsupportedSchema`]
    /// when `schema_version` is not this build's.
    pub fn from_json(input: &str) -> Result<Self, RecordedVerdictError> {
        let parsed: Self = serde_json::from_str(input)?;
        if parsed.schema_version != RECORDED_VERDICT_SCHEMA_VERSION {
            return Err(RecordedVerdictError::UnsupportedSchema {
                found: parsed.schema_version,
                expected: RECORDED_VERDICT_SCHEMA_VERSION,
            });
        }
        Ok(parsed)
    }

    /// Re-evaluates the ADR-0048 gate over the artifact's **embedded legs**
    /// and fails closed unless every recorded field matches the recompute.
    ///
    /// The comparison is exact: `serde_json` round-trips `f64` losslessly
    /// (shortest-round-trip float printing), so a faithful artifact's numbers
    /// compare bit-equal; any visible difference is drift.
    ///
    /// # Errors
    /// [`RecordedVerdictError::Report`] when the embedded legs are malformed;
    /// [`RecordedVerdictError::DecisionDrift`] / [`NumberDrift`] /
    /// [`BudgetDrift`] when the recorded summary disagrees with the legs.
    pub fn verify(&self) -> Result<(), RecordedVerdictError> {
        if self.schema_version != RECORDED_VERDICT_SCHEMA_VERSION {
            return Err(RecordedVerdictError::UnsupportedSchema {
                found: self.schema_version,
                expected: RECORDED_VERDICT_SCHEMA_VERSION,
            });
        }
        let recomputed = adr48_decision(&self.imperative_leg, &self.declarative_leg)?;
        if recomputed.decision != self.decision {
            return Err(RecordedVerdictError::DecisionDrift {
                recorded: self.decision.tag().to_owned(),
                recomputed: recomputed.decision.tag().to_owned(),
            });
        }
        for (field, recorded, recomputed) in [
            (
                "imperative_p95_ms",
                self.imperative_p95_ms,
                recomputed.imperative_p95_ms,
            ),
            (
                "declarative_p95_ms",
                self.declarative_p95_ms,
                recomputed.declarative_p95_ms,
            ),
            (
                "regression_ratio",
                self.regression_ratio,
                recomputed.regression_ratio,
            ),
        ] {
            // Bit-exact comparison is deliberate, not float pedantry: the
            // artifact's numbers must be the legs' numbers, and serde_json's
            // shortest-round-trip printing preserves the bit pattern, so a
            // faithful artifact compares equal at the bits. An epsilon here
            // would let a tampered number hide inside the tolerance.
            if recorded.to_bits() != recomputed.to_bits() {
                return Err(RecordedVerdictError::NumberDrift {
                    field,
                    recorded,
                    recomputed,
                });
            }
        }
        if self.spike_budget_passed != recomputed.spike_budget.passed
            || self.spike_ceiling_ms.to_bits() != recomputed.spike_budget.ceiling.to_bits()
        {
            return Err(RecordedVerdictError::BudgetDrift {
                recorded: self.spike_budget_passed,
                recomputed: recomputed.spike_budget.passed,
            });
        }
        Ok(())
    }
}

impl fmt::Display for RecordedVerdict {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let budget = if self.spike_budget_passed {
            "PASS"
        } else {
            "FAIL"
        };
        write!(
            f,
            "RECORDED_VERDICT schema=v{} {} imperative_p95_ms={:.3} \
             declarative_p95_ms={:.3} ratio={:.3} spike_budget={budget} legs=embedded",
            self.schema_version,
            self.decision.tag(),
            self.imperative_p95_ms,
            self.declarative_p95_ms,
            self.regression_ratio,
        )
    }
}
