//! The ADR-0048 Phase-2 decision gate (FLUX-065) as executable code.
//!
//! ADR-0048 §Decision gates the iOS dev-tier port on measurement, Phase 2:
//!
//! > Proceed with the full port **only if** the spike holds the < 3 ms budget
//! > and does not regress the single-update path by more than 10%. If it
//! > regresses materially, this ADR is **rejected** … Record the numbers
//! > either way; do not leave this as a half-done TODO.
//!
//! This module is the single place that wording lives as code, mirroring how
//! [`crate::gate`] is the single place the §3.10 budgets live. The two inputs
//! are the legs the host harnesses emit: the imperative baseline
//! (`ios-imperative-dev`) and the declarative spike (`ios-declarative-dev`),
//! both `node-mutation` records over the same fixture tree. Both outcomes are
//! valid closures of the ADR-0048 question — [`Adr48Decision`] is a recorded
//! result, not a pass/fail; the gate only fails when the legs themselves are
//! malformed or the collection is incomplete ([`Adr48ReportError`]).

use std::fmt;

use thiserror::Error;

use crate::gate::{Budgets, GateVerdict, evaluate};
use crate::metric::{LatencyMs, MetricKind, MetricRecord, Scenario};

/// The ADR-0048 Phase-2 regression tolerance: the declarative spike may not be
/// slower than the imperative single-update baseline by more than 10%
/// (ADR-0048: "does not regress the single-update path by more than 10%").
pub const REGRESSION_TOLERANCE: f64 = 1.10;

/// The iOS baseline leg: scenario tag of the imperative `FluxUIKit` record.
const IMPERATIVE_LEG: &str = "ios-imperative-dev";

/// The iOS spike leg: scenario tag of the declarative `SwiftUI` record.
const DECLARATIVE_LEG: &str = "ios-declarative-dev";

/// The decision ADR-0048 Phase-2 produces from the two measured legs.
///
/// Both variants close the convergence question: proceeding starts the full
/// `SwiftUI` port; ratifying amends AGENTS.md §0.2 to permit a platform-specific
/// imperative tier on iOS (ADR-0048: "the doctrine yields to the measurement").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Adr48Decision {
    /// The spike held the §3.10 < 3 ms budget and did not regress the
    /// imperative baseline beyond [`REGRESSION_TOLERANCE`] — proceed with the
    /// full declarative port (ADR-0048 accepted by measurement).
    ProceedWithPort,
    /// The spike regressed materially or busted the budget — the ADR is
    /// rejected and the imperative `UIKit` tier is ratified as permanent.
    RatifyImperative,
}

impl Adr48Decision {
    /// The kebab-case tag used in the recorded [`Adr48Verdict`] line.
    #[must_use]
    pub fn tag(self) -> &'static str {
        match self {
            Self::ProceedWithPort => "proceed-with-port",
            Self::RatifyImperative => "ratify-imperative",
        }
    }
}

/// The ADR-0048 Phase-2 verdict with the measured numbers attached.
///
/// ADR-0048: "Record the numbers either way" — every field is populated for
/// both decisions, and [`Display`](fmt::Display) renders one stable
/// machine-parsable line for the CI log.
#[derive(Clone, Debug)]
pub struct Adr48Verdict {
    /// The port-or-ratify decision the gate produced.
    pub decision: Adr48Decision,
    /// The imperative baseline p95 (ms) — the single-update path the spike is
    /// compared against.
    pub imperative_p95_ms: f64,
    /// The declarative spike p95 (ms).
    pub declarative_p95_ms: f64,
    /// `declarative_p95_ms / imperative_p95_ms` — the regression ratio the
    /// tolerance is applied to.
    pub regression_ratio: f64,
    /// The spike's own §3.10 budget verdict (the "< 3 ms" first conjunct).
    pub spike_budget: GateVerdict,
    /// Why the decision fired (empty only when the gate passed clean).
    pub reason: String,
}

impl fmt::Display for Adr48Verdict {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let budget = if self.spike_budget.passed {
            "PASS"
        } else {
            "FAIL"
        };
        write!(
            f,
            "ADR48_DECISION {} imperative_p95_ms={:.3} declarative_p95_ms={:.3} \
             ratio={:.3} spike_budget={budget}",
            self.decision.tag(),
            self.imperative_p95_ms,
            self.declarative_p95_ms,
            self.regression_ratio,
        )
    }
}

/// Why [`adr48_decision`] refused to compare the two legs.
#[derive(Clone, Copy, Debug, PartialEq, Error)]
pub enum Adr48Error {
    /// A leg carried the wrong scenario tag (ADR-0048 names both legs).
    #[error("{leg} leg must be a `{expected}` record, got scenario `{actual:?}`")]
    WrongScenario {
        /// Which leg is malformed: `"imperative"` or `"declarative"`.
        leg: &'static str,
        /// The scenario tag the ADR-0048 gate expects on this leg.
        expected: &'static str,
        /// The scenario the record actually carries.
        actual: Scenario,
    },
    /// A leg is not a `node-mutation` record — the "< 3 ms single-update"
    /// budget is defined over that kind only.
    #[error("{leg} leg must be a `node-mutation` record, got kind `{actual:?}`")]
    WrongKind {
        /// Which leg is malformed: `"imperative"` or `"declarative"`.
        leg: &'static str,
        /// The kind the record actually carries.
        actual: MetricKind,
    },
    /// The two legs were measured against different fixture trees; the
    /// regression ratio would compare unlike fixtures ("on the same device").
    #[error(
        "the two legs must be measured against the same fixture tree \
         (imperative tree_size {imperative}, declarative tree_size {declarative})"
    )]
    TreeSizeMismatch {
        /// The imperative leg's fixture size.
        imperative: u64,
        /// The declarative leg's fixture size.
        declarative: u64,
    },
    /// The baseline p95 is not a positive latency, so the regression ratio is
    /// undefined — a broken measurement, not a free pass.
    #[error("imperative baseline p95 must be a positive latency, got {0} ms")]
    NonPositiveBaseline(f64),
}

/// Why [`adr48_report`] could not evaluate the decision over a collection.
#[derive(Clone, Debug, PartialEq, Error)]
pub enum Adr48ReportError {
    /// The named leg(s) were absent from the collection — a partial
    /// collection must never silently pass as a recorded decision.
    #[error("ADR-0048 decision not evaluable: missing leg(s) {0:?}")]
    MissingLegs(Vec<&'static str>),
    /// A leg appears more than once (e.g. concatenated device runs); picking
    /// one arbitrarily would record numbers that match no single run.
    #[error("ADR-0048 decision ambiguous: leg `{0}` appears more than once")]
    DuplicateLeg(&'static str),
    /// The legs were found but the comparison itself was malformed.
    #[error(transparent)]
    Decision(#[from] Adr48Error),
}

/// Validates one leg's scenario and kind, as the ADR-0048 gate names them.
fn check_leg(
    record: &MetricRecord,
    leg: &'static str,
    scenario: Scenario,
    expected_tag: &'static str,
) -> Result<(), Adr48Error> {
    if record.scenario != scenario {
        return Err(Adr48Error::WrongScenario {
            leg,
            expected: expected_tag,
            actual: record.scenario,
        });
    }
    if record.kind != MetricKind::NodeMutation {
        return Err(Adr48Error::WrongKind {
            leg,
            actual: record.kind,
        });
    }
    Ok(())
}

/// Evaluates the ADR-0048 Phase-2 gate over the two measured legs.
///
/// `imperative` is the `ios-imperative-dev` baseline record and `declarative`
/// the `ios-declarative-dev` spike record, both `node-mutation` over the same
/// fixture tree. The decision is [`Adr48Decision::ProceedWithPort`] only when
/// the spike holds the §3.10 < 3 ms budget (`Budgets::v1`) *and* its p95 is at
/// most [`REGRESSION_TOLERANCE`] × the baseline p95; otherwise
/// [`Adr48Decision::RatifyImperative`]. The numbers are recorded on the
/// verdict either way.
///
/// # Errors
/// [`Adr48Error`] when either leg carries the wrong scenario/kind, the two
/// legs used different fixture trees, or the baseline p95 is not positive.
pub fn adr48_decision(
    imperative: &MetricRecord,
    declarative: &MetricRecord,
) -> Result<Adr48Verdict, Adr48Error> {
    check_leg(
        imperative,
        "imperative",
        Scenario::IosImperativeDev,
        IMPERATIVE_LEG,
    )?;
    check_leg(
        declarative,
        "declarative",
        Scenario::IosDeclarativeDev,
        DECLARATIVE_LEG,
    )?;
    if imperative.tree_size != declarative.tree_size {
        return Err(Adr48Error::TreeSizeMismatch {
            imperative: imperative.tree_size,
            declarative: declarative.tree_size,
        });
    }

    let imperative_p95 = imperative.p95().map_or(0.0, LatencyMs::as_f64);
    let declarative_p95 = declarative.p95().map_or(0.0, LatencyMs::as_f64);
    if imperative_p95 <= 0.0 {
        return Err(Adr48Error::NonPositiveBaseline(imperative_p95));
    }

    let regression_ratio = declarative_p95 / imperative_p95;
    let spike_budget = evaluate(declarative, &Budgets::v1());
    let decision = gate_outcome(&spike_budget, regression_ratio);
    let reason = explain(decision, &spike_budget, regression_ratio);

    Ok(Adr48Verdict {
        decision,
        imperative_p95_ms: imperative_p95,
        declarative_p95_ms: declarative_p95,
        regression_ratio,
        spike_budget,
        reason,
    })
}

/// Applies the two ADR-0048 conjuncts (budget, regression) to pick a decision.
fn gate_outcome(spike_budget: &GateVerdict, regression_ratio: f64) -> Adr48Decision {
    if spike_budget.passed && regression_ratio <= REGRESSION_TOLERANCE {
        Adr48Decision::ProceedWithPort
    } else {
        Adr48Decision::RatifyImperative
    }
}

/// Human-readable justification recorded alongside the decision.
fn explain(decision: Adr48Decision, spike_budget: &GateVerdict, regression_ratio: f64) -> String {
    match decision {
        Adr48Decision::ProceedWithPort => {
            format!(
                "spike holds the §3.10 budget and regresses the imperative \
                 baseline by only {:.1}%",
                (regression_ratio - 1.0) * 100.0
            )
        }
        Adr48Decision::RatifyImperative if !spike_budget.passed => {
            format!("spike busts the §3.10 budget: {}", spike_budget.reason)
        }
        Adr48Decision::RatifyImperative => {
            format!(
                "spike regresses the imperative baseline by {:.1}% \
                 (tolerance {:.1}%)",
                (regression_ratio - 1.0) * 100.0,
                (REGRESSION_TOLERANCE - 1.0) * 100.0
            )
        }
    }
}

/// Locates the two ADR-0048 legs inside a collected record file and runs
/// [`adr48_decision`] over them.
///
/// A CI record file mixes the Android record, the FLUX-056 scroll records and
/// the two iOS legs; this is the entry point the `ci_ondevice` example calls
/// so a partial collection (one leg, not the other) fails closed instead of
/// silently reading as "decision recorded".
///
/// # Errors
/// [`Adr48ReportError::MissingLegs`] naming every absent leg, or
/// [`Adr48ReportError::DuplicateLeg`] when a leg appears more than once, or
/// the underlying [`Adr48Error`] from the comparison.
pub fn adr48_report(records: &[MetricRecord]) -> Result<Adr48Verdict, Adr48ReportError> {
    let mut imperative: Option<&MetricRecord> = None;
    let mut declarative: Option<&MetricRecord> = None;
    for record in records {
        match record.scenario {
            Scenario::IosImperativeDev if record.kind == MetricKind::NodeMutation => {
                if imperative.is_some() {
                    return Err(Adr48ReportError::DuplicateLeg(IMPERATIVE_LEG));
                }
                imperative = Some(record);
            }
            Scenario::IosDeclarativeDev if record.kind == MetricKind::NodeMutation => {
                if declarative.is_some() {
                    return Err(Adr48ReportError::DuplicateLeg(DECLARATIVE_LEG));
                }
                declarative = Some(record);
            }
            _ => {}
        }
    }

    let mut missing: Vec<&'static str> = Vec::new();
    if imperative.is_none() {
        missing.push(IMPERATIVE_LEG);
    }
    if declarative.is_none() {
        missing.push(DECLARATIVE_LEG);
    }
    if !missing.is_empty() {
        return Err(Adr48ReportError::MissingLegs(missing));
    }

    // Both legs were located exactly once (`missing` is empty), so the match's
    // second arm only fires with the legs it names.
    match (imperative, declarative) {
        (Some(base), Some(spike)) => adr48_decision(base, spike).map_err(From::from),
        (_, _) => Err(Adr48ReportError::MissingLegs(missing)),
    }
}
