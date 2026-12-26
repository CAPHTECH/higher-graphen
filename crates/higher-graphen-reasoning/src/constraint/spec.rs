//! Persistent boundary specification for `higher_graphen_reasoning::constraint`.

use crate::obstruction::{Obstruction, ObstructionExplanation, ObstructionType};
use higher_graphen_core::{
    Confidence, CoreError, Id, Provenance, Result, ReviewStatus, Severity, SourceKind, SourceRef,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// One exact integer difference constraint `lhs - rhs <= upper_bound`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DifferenceConstraint {
    /// Stable constraint identifier.
    pub id: Id,
    /// Left-hand variable identifier.
    pub lhs: Id,
    /// Right-hand variable identifier.
    pub rhs: Id,
    /// Exact upper bound on `lhs - rhs`.
    pub upper_bound: i64,
    /// Optional source reference.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<SourceRef>,
}

/// System of exact `i64` difference constraints.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DifferenceSystem {
    /// Owning space identifier.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub space_id: Option<Id>,
    /// Difference constraints (IDs must be unique).
    #[serde(default)]
    pub constraints: Vec<DifferenceConstraint>,
}

/// Minimal negative-cycle witness proving infeasibility of a difference system.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NegativeCycleWitness {
    /// Constraint IDs forming the negative cycle in traversal order.
    pub constraint_ids: Vec<Id>,
    /// Exact sum of `upper_bound` values around the cycle (strictly `< 0`).
    pub total_weight: i128,
}

/// Report returned by [`DifferenceSolver::solve`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DifferenceReport {
    /// True when a feasible integer assignment exists.
    pub satisfiable: bool,
    /// Feasible assignment (`lhs - rhs <= upper_bound` holds for every constraint) when satisfiable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assignment: Option<BTreeMap<Id, i64>>,
    /// Negative-cycle conflict witness when unsatisfiable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub negative_cycle: Option<NegativeCycleWitness>,
    /// Structured `ReviewStatus::Unreviewed` obstructions when unsatisfiable.
    #[serde(default)]
    pub obstructions: Vec<Obstruction>,
}

/// Whether an interval endpoint is inclusive (`Closed`) or exclusive (`Open`).
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BoundKind {
    /// Inclusive bound (`[x` or `x]`).
    Closed,
    /// Exclusive bound (`(x` or `x)`).
    Open,
}

/// Exact integer interval domain `(lo, hi)` minus explicit excluded interior values.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IntervalDomain {
    /// Lower bound `(value, kind)`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lo: Option<(i64, BoundKind)>,
    /// Upper bound `(value, kind)`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hi: Option<(i64, BoundKind)>,
    /// Discrete integer values excluded by disequality (`!=`) constraints.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub excluded: BTreeSet<i64>,
}

impl IntervalDomain {
    /// Returns true when no `i64` integer satisfies `lo`, `hi`, and `!excluded.contains(&v)`.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        let eff_lo = match self.lo {
            None => Some(i64::MIN),
            Some((lo, BoundKind::Closed)) => Some(lo),
            Some((lo, BoundKind::Open)) => lo.checked_add(1),
        };
        let eff_hi = match self.hi {
            None => Some(i64::MAX),
            Some((hi, BoundKind::Closed)) => Some(hi),
            Some((hi, BoundKind::Open)) => hi.checked_sub(1),
        };
        let (Some(a), Some(b)) = (eff_lo, eff_hi) else {
            return true;
        };
        if a > b {
            return true;
        }
        let span = i128::from(b) - i128::from(a) + 1;
        if (self.excluded.len() as i128) < span {
            return false;
        }
        let excluded_in_range = self.excluded.range(a..=b).count() as i128;
        excluded_in_range >= span
    }

    /// Returns true when `value` lies within this domain and is not excluded.
    #[must_use]
    pub fn contains(&self, value: i64) -> bool {
        if self.excluded.contains(&value) {
            return false;
        }
        let lo_ok = self.lo.map_or(true, |(lo, kind)| {
            if kind == BoundKind::Open {
                value > lo
            } else {
                value >= lo
            }
        });
        let hi_ok = self.hi.map_or(true, |(hi, kind)| {
            if kind == BoundKind::Open {
                value < hi
            } else {
                value <= hi
            }
        });
        lo_ok && hi_ok
    }
}

/// Binary ordering operator for integer interval constraints.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OrderOp {
    /// Strictly less than (`lhs < rhs`).
    Lt,
    /// Less than or equal (`lhs <= rhs`).
    Le,
    /// Equal (`lhs == rhs`).
    Eq,
    /// Not equal (`lhs != rhs`).
    Ne,
}

/// One binary interval constraint `lhs op rhs`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IntervalConstraint {
    /// Stable constraint identifier.
    pub id: Id,
    /// Left-hand variable.
    pub lhs: Id,
    /// Ordering relation.
    pub op: OrderOp,
    /// Right-hand variable.
    pub rhs: Id,
    /// Optional source reference.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<SourceRef>,
}

/// Integer interval CSP problem.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IntervalProblem {
    /// Owning space identifier.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub space_id: Option<Id>,
    /// Initial variable domains keyed by variable ID.
    #[serde(default)]
    pub domains: BTreeMap<Id, IntervalDomain>,
    /// Binary ordering constraints between declared variables.
    #[serde(default)]
    pub constraints: Vec<IntervalConstraint>,
}

/// Report returned by [`IntervalSolver::propagate`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IntervalReport {
    /// True when no order-cycle contradiction or AC-3 domain wipeout was detected.
    pub consistent: bool,
    /// Tightened domains keyed by variable ID.
    #[serde(default)]
    pub domains: BTreeMap<Id, IntervalDomain>,
    /// Variable IDs whose domain became empty.
    #[serde(default)]
    pub wiped_out_vars: BTreeSet<Id>,
    /// Structured `ReviewStatus::Unreviewed` obstructions when inconsistent.
    #[serde(default)]
    pub obstructions: Vec<Obstruction>,
}

/// The 13 base relations of Allen's Interval Algebra.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AllenBase {
    /// `X < Y`
    Before = 0,
    /// `X > Y`
    After = 1,
    /// `X m Y`
    Meets = 2,
    /// `X mi Y`
    MetBy = 3,
    /// `X o Y`
    Overlaps = 4,
    /// `X oi Y`
    OverlappedBy = 5,
    /// `X s Y`
    Starts = 6,
    /// `X si Y`
    StartedBy = 7,
    /// `X d Y`
    During = 8,
    /// `X di Y`
    Contains = 9,
    /// `X f Y`
    Finishes = 10,
    /// `X fi Y`
    FinishedBy = 11,
    /// `X = Y`
    Equals = 12,
}

impl AllenBase {
    /// Canonical list of all 13 base relations indexed `0..13`.
    pub const ALL: [Self; 13] = [
        Self::Before,
        Self::After,
        Self::Meets,
        Self::MetBy,
        Self::Overlaps,
        Self::OverlappedBy,
        Self::Starts,
        Self::StartedBy,
        Self::During,
        Self::Contains,
        Self::Finishes,
        Self::FinishedBy,
        Self::Equals,
    ];

    /// Bitmask value containing only this base relation.
    #[must_use]
    pub const fn bit(self) -> u16 {
        1u16 << (self as u16)
    }
}

/// Exact 13-bit subset of Allen's base interval relations.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
pub struct AllenRelationSet(pub u16);

impl AllenRelationSet {
    /// Mask with all 13 base relations set.
    pub const FULL: Self = Self((1u16 << 13) - 1);
    /// Empty (contradictory) relation set.
    pub const EMPTY: Self = Self(0);

    /// Creates a singleton set containing one base relation.
    #[must_use]
    pub const fn singleton(base: AllenBase) -> Self {
        Self(base.bit())
    }

    /// Creates a relation set from a list of base relations.
    #[must_use]
    pub fn from_bases(bases: &[AllenBase]) -> Self {
        let mut mask = 0u16;
        for b in bases {
            mask |= b.bit();
        }
        Self(mask)
    }

    /// Returns true when the relation set contains no base relations.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        (self.0 & Self::FULL.0) == 0
    }

    /// Returns the intersection of two relation sets.
    #[must_use]
    pub const fn intersect(self, other: Self) -> Self {
        Self((self.0 & other.0) & Self::FULL.0)
    }

    /// Returns the union of two relation sets.
    #[must_use]
    pub const fn union(self, other: Self) -> Self {
        Self((self.0 | other.0) & Self::FULL.0)
    }

    /// Returns true when this set contains `base`.
    #[must_use]
    pub const fn contains(self, base: AllenBase) -> bool {
        (self.0 & base.bit()) != 0
    }
}

/// Directed Allen relation constraint between two time intervals.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AllenEdge {
    /// Stable constraint identifier.
    pub id: Id,
    /// First interval identifier.
    pub from: Id,
    /// Second interval identifier.
    pub to: Id,
    /// Allowed subset of the 13 Allen base relations.
    pub relations: AllenRelationSet,
    /// Optional source reference.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<SourceRef>,
}

/// Finite qualitative temporal network over Allen's Interval Algebra.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AllenNetwork {
    /// Owning space identifier.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub space_id: Option<Id>,
    /// Declared interval identifiers (unique).
    #[serde(default)]
    pub intervals: Vec<Id>,
    /// Relation constraints between declared intervals.
    #[serde(default)]
    pub edges: Vec<AllenEdge>,
}

/// Witness triple `(i, j, k)` where path consistency collapsed relation `(i, j)` to empty.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AllenConflictWitness {
    /// First interval.
    pub i: Id,
    /// Second interval.
    pub j: Id,
    /// Intermediate interval causing empty intersection.
    pub k: Id,
}

/// Report returned by [`AllenSolver::check_consistency`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AllenReport {
    /// True when the network is path-consistent (no pair collapsed to empty).
    pub path_consistent: bool,
    /// Tightened upper-triangular relation map `(from, to) -> AllenRelationSet`.
    #[serde(default)]
    pub tightened: BTreeMap<(Id, Id), AllenRelationSet>,
    /// Conflicting triple witness when inconsistent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conflict_witness: Option<AllenConflictWitness>,
    /// Structured `ReviewStatus::Unreviewed` obstructions when inconsistent.
    #[serde(default)]
    pub obstructions: Vec<Obstruction>,
}

/// Contract trait for exact `i64` difference-constraint solvers.
pub trait DifferenceSolver {
    /// Solves `system`, rejecting duplicate IDs and arithmetic overflow cleanly.
    fn solve(&self, system: &DifferenceSystem) -> Result<DifferenceReport>;
}

/// Contract trait for exact `i64` interval CSP (AC-3) propagators.
pub trait IntervalSolver {
    /// Propagates `problem` to arc consistency.
    fn propagate(&self, problem: &IntervalProblem) -> Result<IntervalReport>;
}

/// Contract trait for Allen's Interval Algebra relation ops and PC-2 path consistency.
pub trait AllenSolver {
    /// Returns the converse of a relation set.
    fn converse(&self, relations: AllenRelationSet) -> AllenRelationSet;

    /// Returns the composition `left ∘ right` over the canonical 13×13 table.
    fn compose(&self, left: AllenRelationSet, right: AllenRelationSet) -> AllenRelationSet;

    /// Runs deterministic PC-2 path consistency over `network`.
    fn check_consistency(&self, network: &AllenNetwork) -> Result<AllenReport>;
}

/// Helper building a deterministic `ReviewStatus::Unreviewed` constraint obstruction.
pub fn make_constraint_obstruction(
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

/// Helper returning a standard malformed-field error for constraint validation.
#[must_use]
pub fn constraint_error(field: &'static str, reason: impl Into<String>) -> CoreError {
    CoreError::MalformedField {
        field: field.to_owned(),
        reason: reason.into(),
    }
}
