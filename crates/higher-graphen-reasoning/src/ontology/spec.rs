//! Persistent boundary specification for `higher_graphen_reasoning::ontology`.

use crate::obstruction::{Obstruction, ObstructionExplanation, ObstructionType};
use higher_graphen_core::{
    Confidence, CoreError, Id, Provenance, Result, ReviewStatus, Severity, SourceKind, SourceRef,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// One `EL_bot` TBox axiom kind.
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum TBoxAxiomKind {
    /// `sub ⊑ sup`
    SubClassOf {
        /// Subclass concept.
        sub: Id,
        /// Superclass concept.
        sup: Id,
    },
    /// `left ⊓ right ⊑ sup`
    ConjunctionSubClassOf {
        /// Left conjunct concept.
        left: Id,
        /// Right conjunct concept.
        right: Id,
        /// Superclass concept.
        sup: Id,
    },
    /// `sub ⊑ ∃role.filler`
    SubClassOfExists {
        /// Subclass concept.
        sub: Id,
        /// Existential role.
        role: Id,
        /// Filler concept.
        filler: Id,
    },
    /// `∃role.filler ⊑ sup`
    ExistsSubClassOf {
        /// Existential role.
        role: Id,
        /// Filler concept.
        filler: Id,
        /// Superclass concept.
        sup: Id,
    },
    /// `sub_role ⊑ sup_role`
    RoleInclusion {
        /// Sub-role identifier.
        sub_role: Id,
        /// Super-role identifier.
        sup_role: Id,
    },
    /// `left ⊓ right ⊑ ⊥`
    Disjoint {
        /// First disjoint concept.
        left: Id,
        /// Second disjoint concept.
        right: Id,
    },
}

/// Labeled TBox axiom with provenance and review status.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TBoxAxiom {
    /// Stable axiom identifier.
    pub id: Id,
    /// Axiom formula.
    pub kind: TBoxAxiomKind,
    /// Review status preserved from extraction (`Unreviewed` by default).
    #[serde(default)]
    pub review_status: ReviewStatus,
    /// Optional source span reference.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<SourceRef>,
}

/// One ABox instance assertion.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum ABoxAssertion {
    /// Concept assertion `concept(individual)`.
    ConceptAssertion {
        /// Stable assertion identifier.
        id: Id,
        /// Individual identifier.
        individual: Id,
        /// Concept identifier.
        concept: Id,
        /// Optional source span reference.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        source: Option<SourceRef>,
    },
    /// Role assertion `role(subject, object)`.
    RoleAssertion {
        /// Stable assertion identifier.
        id: Id,
        /// Role identifier.
        role: Id,
        /// Subject individual.
        subject: Id,
        /// Object individual.
        object: Id,
        /// Optional source span reference.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        source: Option<SourceRef>,
    },
}

/// `EL_bot` ontology containing TBox axioms and ABox assertions.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ElOntology {
    /// Owning space identifier.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub space_id: Option<Id>,
    /// Terminological axioms (IDs must be unique).
    #[serde(default)]
    pub tbox: Vec<TBoxAxiom>,
    /// Assertional facts about individuals (IDs must be unique).
    #[serde(default)]
    pub abox: Vec<ABoxAssertion>,
}

/// Bounded options for `EL_bot` classification.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OntologyOptions {
    /// Safety cap on completion rule steps before returning `truncated = true`.
    pub max_steps: usize,
}

impl Default for OntologyOptions {
    fn default() -> Self {
        Self { max_steps: 100_000 }
    }
}

/// Minimal subset of axiom/assertion IDs justifying a contradiction.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JustificationWitness {
    /// Deletion-minimized supporting axiom and assertion IDs.
    pub axiom_ids: BTreeSet<Id>,
}

/// Inconsistency found for a specific ABox individual.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ABoxConflict {
    /// Contradictory individual identifier.
    pub individual: Id,
    /// Minimal justification witness, or `None` when truncation prevented proof minimization.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub justification: Option<JustificationWitness>,
}

/// Deterministic report produced by [`ElClassifier::classify`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OntologyReport {
    /// Subsumption relation `concept -> supersets` (reflexive-transitive when `!truncated`,
    /// sound partial relation when `truncated`).
    #[serde(default)]
    pub subsumptions: BTreeMap<Id, BTreeSet<Id>>,
    /// Derived concept memberships per ABox individual `individual -> concepts`.
    #[serde(default)]
    pub individual_types: BTreeMap<Id, BTreeSet<Id>>,
    /// Unsatisfiable named concepts (`A ⊑ ⊥`) mapped to minimal justifications (`None` if truncated).
    #[serde(default)]
    pub unsatisfiable_concepts: BTreeMap<Id, Option<JustificationWitness>>,
    /// ABox contradictions with minimal justifications.
    #[serde(default)]
    pub abox_inconsistencies: Vec<ABoxConflict>,
    /// Number of completion rule steps executed.
    pub steps_executed: usize,
    /// True when completion stopped at `options.max_steps`.
    pub truncated: bool,
    /// Structured `ReviewStatus::Unreviewed` obstructions for clashes and truncation.
    #[serde(default)]
    pub obstructions: Vec<Obstruction>,
}

/// Contract trait for polynomial-time `EL_bot` description logic classifiers.
///
/// Preconditions:
/// - All axiom and assertion IDs are unique across `ontology.tbox` and `ontology.abox`.
///
/// Postconditions:
/// - When `!truncated`, `subsumptions` is reflexive and transitive over all named concepts;
///   when `truncated`, `subsumptions` is a sound partial relation (may omit transitive edges).
/// - Disjointness violations (`A ⊑ ⊥` or `⊥(individual)`) propagate through existential
///   edges to predecessors and emit minimal justifications excluding irrelevant axioms, plus
///   `ReviewStatus::Unreviewed` obstructions.
/// - Hitting `options.max_steps` sets `truncated = true`, leaves unminimized justifications
///   as `None` (never an empty `BTreeSet`), and emits an obstruction without panicking.
pub trait ElClassifier {
    /// Classifies `ontology` within `options.max_steps`.
    fn classify(&self, ontology: &ElOntology, options: &OntologyOptions) -> Result<OntologyReport>;
}

/// Helper building a deterministic `ReviewStatus::Unreviewed` ontology obstruction.
pub fn make_ontology_obstruction(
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

/// Helper returning a standard malformed-field error for ontology validation.
#[must_use]
pub fn ontology_error(field: &'static str, reason: impl Into<String>) -> CoreError {
    CoreError::MalformedField {
        field: field.to_owned(),
        reason: reason.into(),
    }
}
