//! Persistent boundary specification for `higher_graphen_reasoning::sat`.

use crate::obstruction::{Obstruction, ObstructionExplanation, ObstructionType};
use higher_graphen_core::{
    Confidence, CoreError, Id, Provenance, Result, ReviewStatus, Severity, SourceKind, SourceRef,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Signed propositional literal referencing a named variable.
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SatLiteral {
    /// Variable identifier.
    pub variable: Id,
    /// True when negated (`¬variable`).
    pub negated: bool,
}

impl SatLiteral {
    /// Creates a positive literal.
    #[must_use]
    pub fn pos(variable: Id) -> Self {
        Self {
            variable,
            negated: false,
        }
    }

    /// Creates a negated literal.
    #[must_use]
    pub fn neg(variable: Id) -> Self {
        Self {
            variable,
            negated: true,
        }
    }

    /// Evaluates this literal under an assignment map.
    #[must_use]
    pub fn eval(&self, assignment: &BTreeMap<Id, bool>) -> Option<bool> {
        assignment
            .get(&self.variable)
            .map(|&v| if self.negated { !v } else { v })
    }
}

/// One named CNF clause (disjunction of literals).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CnfClause {
    /// Stable clause identifier.
    pub id: Id,
    /// Literals forming the disjunction (empty clause is immediately unsatisfiable).
    #[serde(default)]
    pub literals: Vec<SatLiteral>,
    /// True for mandatory hard clauses that MCS relaxation may not drop.
    #[serde(default)]
    pub hard: bool,
    /// Optional source span reference.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<SourceRef>,
}

/// Named CNF formula with optional owning space identifier.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CnfFormula {
    /// Owning space identifier.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub space_id: Option<Id>,
    /// Clauses forming the conjunction (clause IDs must be unique).
    #[serde(default)]
    pub clauses: Vec<CnfClause>,
}

/// Bounded options for SAT solving, MUS extraction, and MCS enumeration.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SatOptions {
    /// Maximum conflicts allowed per solver invocation before returning `Unknown`.
    pub max_conflicts: usize,
    /// Maximum number of minimal correction subsets (MCS) to enumerate.
    pub max_mcs: usize,
}

impl Default for SatOptions {
    fn default() -> Self {
        Self {
            max_conflicts: 100_000,
            max_mcs: 16,
        }
    }
}

/// Verdict returned by [`SatSolver::solve`].
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum SatVerdict {
    /// Formula is satisfiable under the given complete assignment witness.
    Sat(BTreeMap<Id, bool>),
    /// Formula is unsatisfiable.
    Unsat,
    /// Search exceeded `max_conflicts`.
    Unknown {
        /// Human-readable reason.
        reason: String,
    },
}

/// Deterministic report produced by [`SatSolver::solve`].
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SatReport {
    /// Solver verdict and optional witness.
    pub verdict: SatVerdict,
    /// Conflicts encountered during search.
    pub conflicts: usize,
    /// Decision steps executed during search.
    pub decisions: usize,
}

/// Irreducible minimal unsatisfiable subset (MUS) report.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MusReport {
    /// Irreducible subset of clause IDs whose conjunction is unsatisfiable.
    pub clause_ids: BTreeSet<Id>,
    /// Structured `ReviewStatus::Unreviewed` obstruction referencing the MUS.
    pub obstruction: Obstruction,
}

/// One minimal correction subset (MCS) repair candidate.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct McsCandidate {
    /// Minimal set of soft (non-hard) clause IDs whose relaxation restores satisfiability.
    pub relax_clause_ids: BTreeSet<Id>,
    /// Always `ReviewStatus::Unreviewed` until explicitly accepted by a reviewer.
    pub review_status: ReviewStatus,
}

/// Deterministic report produced by [`MusMcsExtractor::enumerate_mcs`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct McsReport {
    /// Whether the original formula was already satisfiable.
    pub satisfiable: bool,
    /// Discovered minimal correction subsets (sorted canonically).
    #[serde(default)]
    pub candidates: Vec<McsCandidate>,
    /// True when enumeration stopped at `max_mcs` or conflict budget.
    pub truncated: bool,
    /// Optional structured obstruction when hard clauses alone are unsatisfiable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hard_obstruction: Option<Obstruction>,
}

/// Contract trait for deterministic propositional SAT solvers.
///
/// Preconditions:
/// - All clause IDs in `formula.clauses` are unique.
///
/// Postconditions:
/// - When `Sat(model)` is returned, every clause in `formula` evaluates to `true`.
/// - When `Unsat` is returned, no assignment satisfies `formula`.
/// - Deterministic across repeated invocations.
pub trait SatSolver {
    /// Solves `formula` within `options.max_conflicts`.
    fn solve(&self, formula: &CnfFormula, options: &SatOptions) -> Result<SatReport>;
}

/// Contract trait for exact MUS extraction and bounded MCS enumeration.
///
/// Postconditions:
/// - Any returned MUS is UNSAT, and removing any single clause from it is provably SAT
///   (inconclusive `Unknown` deletion trials MUST NOT be treated as proof of necessity;
///   return `Ok(None)` if irreducibility cannot be established within `max_conflicts`).
/// - Any returned MCS contains only non-hard clause IDs, relaxing it makes the formula SAT,
///   no strict subset makes it SAT, and `review_status == ReviewStatus::Unreviewed`.
pub trait MusMcsExtractor {
    /// Returns `Ok(None)` if `formula` is satisfiable or unknown; `Ok(Some(mus))` if UNSAT.
    fn extract_mus(&self, formula: &CnfFormula, options: &SatOptions) -> Result<Option<MusReport>>;

    /// Enumerates up to `options.max_mcs` minimal correction subsets of non-hard clauses.
    fn enumerate_mcs(&self, formula: &CnfFormula, options: &SatOptions) -> Result<McsReport>;
}

/// Helper building a deterministic `ReviewStatus::Unreviewed` SAT obstruction.
pub fn make_sat_obstruction(
    id: Id,
    space_id: &Id,
    summary: impl Into<String>,
    details: impl Into<String>,
) -> Result<Obstruction> {
    let prov = Provenance::new(
        SourceRef::new(SourceKind::custom("analysis")?),
        Confidence::new(1.0)?,
    )
    .with_review_status(ReviewStatus::Unreviewed);
    let explanation = ObstructionExplanation::new(summary)?.with_details(details)?;
    Ok(Obstruction::new(
        id,
        space_id.clone(),
        ObstructionType::ConstraintUnsatisfied,
        explanation,
        Severity::High,
        prov,
    ))
}

/// Helper returning a standard malformed-field error for SAT validation.
#[must_use]
pub fn sat_error(field: &'static str, reason: impl Into<String>) -> CoreError {
    CoreError::MalformedField {
        field: field.to_owned(),
        reason: reason.into(),
    }
}
