//! Collection-level ADR-0048 reporting.
//!
//! Locates the two ADR-0048 legs (`ios-imperative-dev` baseline,
//! `ios-declarative-dev` spike) inside a collected record file and runs the
//! two-leg [`adr48_decision`] gate over them. This is the entry point the
//! `ci_ondevice --adr48-decision` example calls, so a partial collection (one
//! leg, not the other) fails closed instead of silently reading as "decision
//! recorded".

use thiserror::Error;

use crate::adr48::{Adr48Error, Adr48Verdict, DECLARATIVE_LEG, IMPERATIVE_LEG, adr48_decision};
use crate::metric::{MetricKind, MetricRecord, Scenario};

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

/// The two ADR-0048 legs located inside a collection, borrowed from it.
///
/// Produced by [`adr48_legs`]; consumed by [`adr48_decision`] and by the
/// recorded-verdict artifact (FLUX-065), which embeds both legs.
#[derive(Clone, Copy, Debug)]
pub struct Adr48Legs<'a> {
    /// The `ios-imperative-dev` baseline record.
    pub imperative: &'a MetricRecord,
    /// The `ios-declarative-dev` spike record.
    pub declarative: &'a MetricRecord,
}

/// Locates the two ADR-0048 legs inside a collected record file without
/// evaluating the decision — the scan callers share when they need the legs
/// themselves (e.g. building a [`crate::adr48::recorded::RecordedVerdict`]).
///
/// A CI record file mixes the Android record, the FLUX-056 scroll records and
/// the two iOS legs; a partial collection (one leg, not the other) fails
/// closed ([`Adr48ReportError::MissingLegs`]) instead of silently reading as
/// "decision recorded".
///
/// # Errors
/// [`Adr48ReportError::MissingLegs`] naming every absent leg, or
/// [`Adr48ReportError::DuplicateLeg`] when a leg appears more than once.
pub fn adr48_legs(records: &[MetricRecord]) -> Result<Adr48Legs<'_>, Adr48ReportError> {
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
        (Some(imperative), Some(declarative)) => Ok(Adr48Legs {
            imperative,
            declarative,
        }),
        (_, _) => Err(Adr48ReportError::MissingLegs(missing)),
    }
}

/// Locates the two ADR-0048 legs inside a collected record file and runs
/// [`adr48_decision`] over them.
///
/// A CI record file mixes the Android record, the FLUX-056 scroll records and
/// the two iOS legs; a partial collection (one leg, not the other) fails
/// closed ([`Adr48ReportError::MissingLegs`]) instead of silently reading as
/// "decision recorded".
///
/// # Errors
/// [`Adr48ReportError::MissingLegs`] naming every absent leg, or
/// [`Adr48ReportError::DuplicateLeg`] when a leg appears more than once, or
/// the underlying [`Adr48Error`] from the comparison.
pub fn adr48_report(records: &[MetricRecord]) -> Result<Adr48Verdict, Adr48ReportError> {
    let legs = adr48_legs(records)?;
    adr48_decision(legs.imperative, legs.declarative).map_err(Adr48ReportError::Decision)
}
