//! Persistent boundary specification for `higher_graphen_reasoning::deontic`.

use crate::obstruction::{Obstruction, ObstructionExplanation, ObstructionType};
use higher_graphen_core::{
    Confidence, CoreError, Id, Provenance, Result, ReviewStatus, Severity, SourceKind, SourceRef,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Normative deontic modality.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeonticModality {
    /// Mandatory obligation `O(action)`.
    Obligation,
    /// Discretionary permission `P(action)` (note: `P(a) ∧ P(¬a)` is consistent!).
    Permission,
    /// Prohibition `F(action)`.
    Prohibition,
}

/// Signed action literal targeted by a deontic norm.
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActionLiteral {
    /// Action identifier.
    pub action: Id,
    /// True when negated (`¬action`).
    pub negated: bool,
}

impl ActionLiteral {
    /// Creates a positive action literal.
    #[must_use]
    pub fn pos(action: Id) -> Self {
        Self {
            action,
            negated: false,
        }
    }

    /// Creates a negated action literal.
    #[must_use]
    pub fn neg(action: Id) -> Self {
        Self {
            action,
            negated: true,
        }
    }

    /// Returns the complementary literal.
    #[must_use]
    pub fn complement(&self) -> Self {
        Self {
            action: self.action.clone(),
            negated: !self.negated,
        }
    }
}

/// One conditional normative rule `conditions => modality(target)` within `scope`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeonticNorm {
    /// Stable norm identifier.
    pub id: Id,
    /// Actor or domain scope identifier.
    pub scope: Id,
    /// Conditions that must all be active for this norm to fire.
    #[serde(default)]
    pub conditions: BTreeSet<Id>,
    /// Deontic modality (`obligation`, `permission`, `prohibition`).
    pub modality: DeonticModality,
    /// Target action literal.
    pub target: ActionLiteral,
    /// Optional contrary-to-duty trigger: if this norm is violated (`id` present in
    /// [`DeonticContext::violated_norm_ids`]), marks the repair norm IDs triggered by
    /// the violation regardless of modality.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub contrary_to_duty_triggers: Vec<Id>,
    /// Higher rank denotes stronger entrenchment / priority.
    pub entrenchment: u32,
    /// Monotonic effective version or epoch sequence number.
    pub effective_version: u64,
    /// Review status preserved from extraction (`Unreviewed` by default).
    #[serde(default)]
    pub review_status: ReviewStatus,
    /// Optional source span reference.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<SourceRef>,
}

fn default_true() -> bool {
    true
}

/// Evaluation context for deontic norm checking.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeonticContext {
    /// Owning space identifier.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub space_id: Option<Id>,
    /// Active condition identifiers triggering conditional norms.
    #[serde(default)]
    pub active_conditions: BTreeSet<Id>,
    /// Actions explicitly marked as violated (activating contrary-to-duty norms).
    #[serde(default)]
    pub violated_norm_ids: BTreeSet<Id>,
    /// Explicit revision policy: when `true`, a strictly newer `effective_version`
    /// supersedes an older conflicting norm of the same entrenchment rank.
    #[serde(default)]
    pub supersedes_lower_versions: bool,
    /// Authority policy: when `true` (the default), a strictly higher `entrenchment`
    /// rank supersedes a lower-entrenchment conflicting norm. When `false`,
    /// cross-entrenchment conflicts remain active and unresolved even if
    /// `supersedes_lower_versions` is `true`.
    #[serde(default = "default_true")]
    pub supersedes_lower_entrenchment: bool,
}

impl Default for DeonticContext {
    fn default() -> Self {
        Self {
            space_id: None,
            active_conditions: BTreeSet::new(),
            violated_norm_ids: BTreeSet::new(),
            supersedes_lower_versions: false,
            supersedes_lower_entrenchment: true,
        }
    }
}

/// Reason one active deontic norm superseded another conflicting norm.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SupersessionReason {
    /// Winner had strictly higher `entrenchment` while `supersedes_lower_entrenchment` was `true`.
    HigherEntrenchment,
    /// Winner had equal `entrenchment` and strictly newer `effective_version` while `supersedes_lower_versions` was `true`.
    NewerVersion,
}

/// Provenance record identifying the winning norm and rule that superseded a loser norm.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NormSupersession {
    /// Deterministically highest-ranked active non-superseded conflicting norm that won.
    pub winner_norm_id: Id,
    /// Policy rule justifying the supersession.
    pub reason: SupersessionReason,
}

/// Kind of normative conflict detected.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NormConflictKind {
    /// Obligation `O(a)` clashes with Prohibition `F(a)`.
    ObligationProhibition,
    /// Permission `P(a)` clashes with Prohibition `F(a)`.
    PermissionProhibition,
    /// Contrary-to-duty obligation clashes with another active prohibition/obligation.
    ContraryToDuty,
}

/// Concrete norm conflict between two active norms.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NormConflict {
    /// Conflict kind.
    pub kind: NormConflictKind,
    /// First conflicting norm ID.
    pub first_norm_id: Id,
    /// Second conflicting norm ID.
    pub second_norm_id: Id,
    /// Shared scope identifier.
    pub scope: Id,
    /// Shared action identifier.
    pub action: Id,
}

/// Deterministic report produced by [`DeonticChecker::check`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeonticReport {
    /// Active norm IDs after filtering conditions (excluding superseded norms).
    #[serde(default)]
    pub active_norm_ids: BTreeSet<Id>,
    /// Norm IDs cleanly superseded by higher entrenchment or explicit newer version.
    #[serde(default)]
    pub superseded_norm_ids: BTreeSet<Id>,
    /// Per-loser provenance explaining which norm won and why.
    ///
    /// Invariant for reports returned by [`DeonticChecker::check`]: keys equal
    /// `superseded_norm_ids`. Legacy deserialized reports may omit this field
    /// even when `superseded_norm_ids` is non-empty.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub superseded_reasons: BTreeMap<Id, NormSupersession>,
    /// Unresolved normative conflicts (empty when consistent).
    #[serde(default)]
    pub conflicts: Vec<NormConflict>,
    /// Structured `ReviewStatus::Unreviewed` obstructions for each unresolved conflict.
    #[serde(default)]
    pub obstructions: Vec<Obstruction>,
}

/// One proposition entry inside a finite entrenchment-ordered belief base.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BeliefItem {
    /// Stable item identifier.
    pub id: Id,
    /// Proposition identifier.
    pub proposition: Id,
    /// True when negated (`¬proposition`).
    pub negated: bool,
    /// Higher rank resists retraction during AGM contraction/revision.
    pub entrenchment: u32,
    /// Monotonic version or decision epoch.
    pub version: u64,
    /// Optional source span reference.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<SourceRef>,
}

/// Finite belief base keyed by item insertion order with unique item IDs.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BeliefBase {
    /// Owning space identifier.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub space_id: Option<Id>,
    /// Belief items currently held.
    #[serde(default)]
    pub items: Vec<BeliefItem>,
}

impl BeliefBase {
    /// Returns true when the base contains a literal matching `(proposition, negated)`.
    #[must_use]
    pub fn contains_literal(&self, proposition: &Id, negated: bool) -> bool {
        self.items
            .iter()
            .any(|item| &item.proposition == proposition && item.negated == negated)
    }

    /// Returns a map of item IDs currently held.
    #[must_use]
    pub fn item_ids(&self) -> BTreeSet<Id> {
        self.items.iter().map(|i| i.id.clone()).collect()
    }
}

/// AGM-inspired revision operation over a [`BeliefBase`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum RevisionOperation {
    /// Expansion (`K + φ`): adds item without retracting conflicts (conflicts emit obstructions).
    Expand(BeliefItem),
    /// Contraction (`K ÷ φ`): minimally removes items matching `(proposition, negated)`.
    Contract {
        /// Proposition to contract.
        proposition: Id,
        /// Polarity to contract.
        negated: bool,
    },
    /// Revision (`K * φ`): contracts `¬φ` respecting entrenchment/version, then adds `φ`.
    Revise(BeliefItem),
}

/// Deterministic report produced by [`BeliefReviser::apply`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RevisionReport {
    /// Resulting belief base after applying the operation.
    pub resulting_base: BeliefBase,
    /// Item IDs retracted by contraction/revision.
    #[serde(default)]
    pub retracted_ids: BTreeSet<Id>,
    /// Item IDs cleanly superseded by a newer/higher-entrenchment item.
    #[serde(default)]
    pub superseded_ids: BTreeSet<Id>,
    /// Conflicting proposition pairs remaining unresolved (`ReviewStatus::Unreviewed`).
    #[serde(default)]
    pub unresolved_obstructions: Vec<Obstruction>,
    /// Remaining literal polarity map (`proposition -> set of polarities`).
    #[serde(default)]
    pub polarity_index: BTreeMap<Id, BTreeSet<bool>>,
}

/// Contract trait for conditional deontic logic (`O`/`P`/`F`) conflict checkers.
///
/// Postconditions:
/// - `P(a) ∧ P(¬a)` is ALWAYS accepted as non-conflicting.
/// - `O(a) ∧ F(a)` -> `ObligationProhibition`; `P(a) ∧ F(a)` -> `PermissionProhibition`;
///   signed dualities (`F(a) ≡ O(¬a)`): `O(a) ∧ P(¬a)`, `O(¬a) ∧ P(a)`, `O(a) ∧ O(¬a)`, `F(a) ∧ F(¬a)`
///   are also flagged as conflicts.
/// - `supersedes_lower_entrenchment == true && winner.entrenchment > loser.entrenchment`
///   -> loser is superseded with [`SupersessionReason::HigherEntrenchment`].
/// - `winner.entrenchment == loser.entrenchment && supersedes_lower_versions == true && winner.effective_version > loser.effective_version`
///   -> loser is superseded with [`SupersessionReason::NewerVersion`].
/// - When `supersedes_lower_entrenchment == false`, cross-entrenchment conflicts are NOT
///   superseded (even when `supersedes_lower_versions == true`), preventing lower-authority
///   newer norms from overriding higher-authority norms.
/// - Invariant for reports returned by [`Self::check`]: `superseded_reasons.keys()` equals
///   `superseded_norm_ids`, and `winner_norm_id` is deterministically the highest-ranked
///   active non-superseded conflicting norm `(Reverse(entrenchment), Reverse(effective_version), id)`.
///   (Legacy deserialized [`DeonticReport`] values may omit `superseded_reasons`.)
/// - Equal-priority, unresolved conflicts emit `Obstruction` with `ReviewStatus::Unreviewed`.
pub trait DeonticChecker {
    /// Checks consistency across `norms` under `context`.
    fn check(&self, norms: &[DeonticNorm], context: &DeonticContext) -> Result<DeonticReport>;
}

/// Contract trait for finite entrenchment-ordered AGM belief revision.
///
/// Postconditions:
/// - `Expand`: **Inclusion** (`old_ids ⊆ new_ids`), flags coexisting `φ ∧ ¬φ` as `Unreviewed` obstructions.
/// - `Contract`: removes all items matching `(proposition, negated)` without touching unrelated propositions,
///   recomputing `unresolved_obstructions` for any remaining contradictory polarities.
/// - `Revise`: **Success** (when not strictly dominated by higher entrenchment), **Consistency**
///   (retracts `¬φ` so `resulting_base` never retains both `φ` and `¬φ`: records `superseded_ids` when
///   higher entrenchment or explicit newer version supersedes `¬φ`, or `retracted_ids` + `Unreviewed`
///   obstruction when equal-priority without `supersedes_lower_versions`), **Vacuity** (when `¬φ` absent,
///   identical to `Expand`), **Minimal Retraction**.
pub trait BeliefReviser {
    /// Applies `operation` to `base`.
    fn apply(
        &self,
        base: &BeliefBase,
        operation: &RevisionOperation,
        supersedes_lower_versions: bool,
    ) -> Result<RevisionReport>;
}

/// Helper building a deterministic `ReviewStatus::Unreviewed` deontic obstruction.
pub fn make_deontic_obstruction(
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

/// Helper returning a standard malformed-field error for deontic validation.
#[must_use]
pub fn deontic_error(field: &'static str, reason: impl Into<String>) -> CoreError {
    CoreError::MalformedField {
        field: field.to_owned(),
        reason: reason.into(),
    }
}
