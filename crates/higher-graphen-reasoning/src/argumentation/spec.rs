//! Persistent boundary specification for `higher_graphen_reasoning::argumentation`.

use crate::obstruction::{Obstruction, ObstructionExplanation, ObstructionType};
use higher_graphen_core::{
    Confidence, CoreError, Id, Provenance, Result, ReviewStatus, Severity, SourceKind, SourceRef,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// One abstract argument node.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Argument {
    /// Stable argument identifier.
    pub id: Id,
    /// Optional human-readable claim text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// Review status preserved from extraction (`Unreviewed` by default).
    #[serde(default)]
    pub review_status: ReviewStatus,
    /// Optional source span reference.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<SourceRef>,
}

/// Directed attack `attacker -> target`.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Attack {
    /// Attacking argument identifier.
    pub attacker: Id,
    /// Attacked argument identifier.
    pub target: Id,
}

/// Strict preference ordering `preferred > less_preferred`.
///
/// Under ASPIC+/Amgoud-Cayrol defeat semantics, an attack `a -> b` fails to
/// defeat `b` when `b > a` is declared.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Preference {
    /// Strictly preferred argument identifier.
    pub preferred: Id,
    /// Strictly less preferred argument identifier.
    pub less_preferred: Id,
}

/// Finite Dung abstract argumentation framework with optional preferences.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArgumentationFramework {
    /// Owning space identifier.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub space_id: Option<Id>,
    /// Declared arguments (unique IDs).
    #[serde(default)]
    pub arguments: Vec<Argument>,
    /// Directed attack relations between declared arguments.
    #[serde(default)]
    pub attacks: Vec<Attack>,
    /// Strict preference pairs (`preferred > less_preferred`).
    #[serde(default)]
    pub preferences: Vec<Preference>,
}

/// Bounded options for argumentation analysis.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArgumentationOptions {
    /// Maximum number of extensions enumerated per semantics kind.
    pub max_extensions: usize,
    /// Argument count ceiling for exact enumeration of admissible/complete/preferred/stable extensions.
    /// Grounded extension remains polynomial-time and unbounded.
    pub max_arguments_for_preferred: usize,
}

impl Default for ArgumentationOptions {
    fn default() -> Self {
        Self {
            max_extensions: 64,
            max_arguments_for_preferred: 24,
        }
    }
}

/// Dung extension semantics category.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExtensionKind {
    /// Unique minimal complete extension (least fixed point of characteristic function).
    Grounded,
    /// Conflict-free set defending all of its members.
    Admissible,
    /// Admissible set containing every argument it defends.
    Complete,
    /// Subset-maximal admissible extension.
    Preferred,
    /// Conflict-free set attacking every argument outside itself.
    Stable,
}

/// Acceptance verdict for an argument under a chosen semantics.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AcceptanceStatus {
    /// Present in every extension of the semantics.
    SkepticallyAccepted,
    /// Present in at least one, but not all, extensions.
    CredulouslyAccepted,
    /// Absent from every extension.
    Rejected,
}

/// Compact defense/attack witness explaining an argument's status.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AttackDefenseWitness {
    /// Target argument identifier.
    pub argument_id: Id,
    /// Arguments defeating `argument_id` (after applying preferences).
    #[serde(default)]
    pub defeated_by: BTreeSet<Id>,
    /// Arguments defending `argument_id` by defeating its attackers.
    #[serde(default)]
    pub defended_by: BTreeSet<Id>,
}

/// Deterministic report produced by [`ArgumentationSolver::analyze`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArgumentationReport {
    /// Unique grounded extension (always exact and polynomial-time).
    pub grounded_extension: BTreeSet<Id>,
    /// Effective defeat graph after preference filtering (`attacker -> targets`).
    pub defeats: BTreeMap<Id, BTreeSet<Id>>,
    /// Admissible extensions (sorted canonically, bounded by `max_extensions`).
    #[serde(default)]
    pub admissible_extensions: Vec<BTreeSet<Id>>,
    /// Complete extensions (sorted canonically, bounded by `max_extensions`).
    #[serde(default)]
    pub complete_extensions: Vec<BTreeSet<Id>>,
    /// Preferred extensions (sorted canonically, bounded by `max_extensions`).
    #[serde(default)]
    pub preferred_extensions: Vec<BTreeSet<Id>>,
    /// Stable extensions (sorted canonically, bounded by `max_extensions`).
    #[serde(default)]
    pub stable_extensions: Vec<BTreeSet<Id>>,
    /// Per-argument acceptance status under preferred semantics (falls back to grounded whenever `truncated` is `true`).
    #[serde(default)]
    pub acceptance: BTreeMap<Id, AcceptanceStatus>,
    /// Per-argument attack/defense witness summaries.
    #[serde(default)]
    pub witnesses: BTreeMap<Id, AttackDefenseWitness>,
    /// True when exact enumeration hit `max_extensions` or `max_arguments_for_preferred`.
    pub truncated: bool,
    /// Structured obstructions for unreconciled conflicts, cycles, or truncation bounds.
    #[serde(default)]
    pub obstructions: Vec<Obstruction>,
}

/// Propositional literal used by the defeasible logic layer.
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Literal {
    /// Atom identifier.
    pub atom: Id,
    /// True when negated (`¬atom`).
    pub negated: bool,
}

impl Literal {
    /// Creates a positive literal.
    #[must_use]
    pub fn pos(atom: Id) -> Self {
        Self {
            atom,
            negated: false,
        }
    }

    /// Creates a negated literal.
    #[must_use]
    pub fn neg(atom: Id) -> Self {
        Self {
            atom,
            negated: true,
        }
    }

    /// Returns the complementary literal.
    #[must_use]
    pub fn complement(&self) -> Self {
        Self {
            atom: self.atom.clone(),
            negated: !self.negated,
        }
    }
}

/// Rule strength in priority-aware defeasible logic.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleStrength {
    /// Strict rule (`A -> B`): indisputable once antecedents hold.
    Strict,
    /// Defeasible rule (`A => B`): holds unless defeated by a stronger rule or defeater.
    Defeasible,
    /// Defeater (`A ~> ¬B`): blocks the opposite conclusion without establishing its own.
    Defeater,
}

/// One labeled rule in a defeasible theory.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DefeasibleRule {
    /// Stable rule identifier.
    pub id: Id,
    /// Rule strength (`strict`, `defeasible`, `defeater`).
    pub strength: RuleStrength,
    /// Antecedent literals (all must hold for the rule to fire).
    #[serde(default)]
    pub antecedents: Vec<Literal>,
    /// Consequent literal.
    pub consequent: Literal,
    /// Review status preserved from extraction (`Unreviewed` by default).
    #[serde(default)]
    pub review_status: ReviewStatus,
    /// Optional source reference.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<SourceRef>,
}

/// Superiority relation declaring `superior > inferior` between rules.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Superiority {
    /// Rule that overrides `inferior`.
    pub superior: Id,
    /// Rule overridden by `superior`.
    pub inferior: Id,
}

/// Priority-aware defeasible logic theory.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DefeasibleTheory {
    /// Owning space identifier.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub space_id: Option<Id>,
    /// Established indisputable facts.
    #[serde(default)]
    pub facts: Vec<Literal>,
    /// Labeled strict, defeasible, and defeater rules.
    #[serde(default)]
    pub rules: Vec<DefeasibleRule>,
    /// Explicit superiority relations (`superior > inferior`).
    #[serde(default)]
    pub superiorities: Vec<Superiority>,
}

/// Proof tag assigned to a literal in a defeasible theory.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProofTag {
    /// Provable strictly from facts and strict rules (`+Δ`).
    DefiniteProvable,
    /// Refuted strictly (`-Δ` with complement `+Δ`).
    DefiniteRefuted,
    /// Defeasibly provable after priority resolution (`+∂`).
    DefeasiblyProvable,
    /// Defeasibly refuted (`+∂` for complement).
    DefeasiblyRefuted,
    /// Unresolved atom due to contradictory strict derivations/facts, competing rules without
    /// decisive superiority, an undefeated defeater, or an oscillation cycle.
    Ambiguous,
}

/// Deterministic report produced by [`DefeasibleEvaluator::evaluate`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DefeasibleReport {
    /// Partial map of proof tags for established or ambiguous atoms (undecided atoms are omitted).
    #[serde(default)]
    pub atom_tags: BTreeMap<Id, ProofTag>,
    /// Atoms definitively or defeasibly provable as positive literals.
    #[serde(default)]
    pub provable_positive: BTreeSet<Id>,
    /// Atoms definitively or defeasibly provable as negative literals.
    #[serde(default)]
    pub provable_negative: BTreeSet<Id>,
    /// Atoms unresolved due to contradictory strict derivations/facts, competing rules,
    /// undefeated defeaters, or oscillation cycles.
    #[serde(default)]
    pub ambiguous_atoms: BTreeSet<Id>,
    /// Rule IDs that fired but were overridden by strictly superior rules/defeaters.
    #[serde(default)]
    pub overridden_rules: BTreeSet<Id>,
    /// Structured obstructions emitted only for unreconciled strict clashes or ambiguities.
    #[serde(default)]
    pub obstructions: Vec<Obstruction>,
}

/// One branch of rules and superiority relations evaluated in a dual-theory comparison.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DefeasibleTheoryBranch {
    /// Labeled strict, defeasible, and defeater rules belonging to this branch.
    #[serde(default)]
    pub rules: Vec<DefeasibleRule>,
    /// Explicit superiority relations (`superior > inferior`) belonging to this branch.
    #[serde(default)]
    pub superiorities: Vec<Superiority>,
}

/// Input payload comparing two defeasible theory branches over shared facts.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DefeasibleComparisonInput {
    /// Optional owning space identifier shared by both evaluations and emitted obstructions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub space_id: Option<Id>,
    /// Established indisputable facts shared by both branches.
    #[serde(default)]
    pub facts: Vec<Literal>,
    /// Left defeasible theory branch (rules and superiorities).
    pub left_theory: DefeasibleTheoryBranch,
    /// Right defeasible theory branch (rules and superiorities).
    pub right_theory: DefeasibleTheoryBranch,
}

/// Atom whose proof tag differs between left and right defeasible theory branches.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DivergentAtom {
    /// Identifier of the divergent atom.
    pub atom: Id,
    /// Proof tag produced by the left branch (`None` when undecided).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub left_tag: Option<ProofTag>,
    /// Proof tag produced by the right branch (`None` when undecided).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub right_tag: Option<ProofTag>,
}

/// Deterministic report produced by [`DefeasibleComparator::compare`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DefeasibleComparisonReport {
    /// Proof tags produced by evaluating `left_theory` over the shared `facts` and `space_id`.
    #[serde(default)]
    pub left_atom_tags: BTreeMap<Id, ProofTag>,
    /// Proof tags produced by evaluating `right_theory` over the shared `facts` and `space_id`.
    #[serde(default)]
    pub right_atom_tags: BTreeMap<Id, ProofTag>,
    /// Atoms sorted by `atom` whose left and right proof tags differ.
    #[serde(default)]
    pub divergent_atoms: Vec<DivergentAtom>,
    /// One deterministic `ReviewStatus::Unreviewed` obstruction per divergent atom.
    #[serde(default)]
    pub obstructions: Vec<Obstruction>,
}

/// Contract trait for Dung abstract argumentation solvers.
///
/// Preconditions:
/// - All argument IDs in `framework.arguments` are unique.
/// - Every `attacker`, `target`, `preferred`, `less_preferred` references a declared argument.
/// - `framework.preferences` is acyclic (contradictory `a > b` and `b > a` are rejected).
///
/// Postconditions:
/// - Grounded extension is exact (least fixed point of Dung's characteristic function).
/// - All returned extensions are conflict-free under the defeat graph.
/// - Outputs are deterministic across repeated calls.
/// - Unreconciled conflict cycles and truncation bounds emit `Obstruction` records with
///   `ReviewStatus::Unreviewed` provenance.
pub trait ArgumentationSolver {
    /// Evaluates Dung semantics over `framework`.
    fn analyze(
        &self,
        framework: &ArgumentationFramework,
        options: &ArgumentationOptions,
    ) -> Result<ArgumentationReport>;
}

/// Contract trait for priority-aware defeasible logic evaluators.
///
/// Preconditions:
/// - All rule IDs in `theory.rules` are unique.
/// - Every `superior` and `inferior` references a declared rule.
/// - `theory.superiorities` is acyclic.
///
/// Postconditions:
/// - Resolved rule -> exception -> counter-exception chains emit zero false obstructions.
/// - Unprioritized competing defeasible rules emit `Ambiguous` tags and `Unreviewed` obstructions.
/// - Contradictory strict conclusions (e.g. fact `a` and fact `¬a`) emit `Obstruction` records.
pub trait DefeasibleEvaluator {
    /// Evaluates a defeasible theory and emits proof tags plus obstructions.
    fn evaluate(
        &self,
        theory: &DefeasibleTheory,
        options: &ArgumentationOptions,
    ) -> Result<DefeasibleReport>;
}

/// Contract trait for comparing two defeasible theory branches over shared facts.
///
/// Preconditions:
/// - Both `input.left_theory` and `input.right_theory`, when combined with `input.facts`
///   and `input.space_id`, satisfy [`DefeasibleEvaluator`] preconditions: unique rule IDs
///   within each branch, valid superiority references within each branch, and acyclic
///   superiority graphs.
///
/// Postconditions:
/// - `left_atom_tags` and `right_atom_tags` equal the `atom_tags` obtained by evaluating
///   each branch independently over the shared `facts` and `space_id`.
/// - `divergent_atoms` is sorted deterministically by `atom` and contains every atom where
///   `left_atom_tags.get(atom) != right_atom_tags.get(atom)` (including decided `Some(_)`
///   vs undecided `None`). Agreeing `Ambiguous == Ambiguous` (or both undecided
///   `None == None`) is NOT divergent.
/// - `obstructions` contains one deterministic `ReviewStatus::Unreviewed` obstruction per
///   divergent atom (with id `obs/defeasible/compare/{idx}`, empty when `divergent_atoms`
///   is empty). Opposite-polarity conclusions (`DefiniteProvable`/`DefeasiblyProvable` vs
///   `DefiniteRefuted`/`DefeasiblyRefuted`) use `Severity::High`; all other divergences
///   (e.g., decided vs `Ambiguous`/`None`) use `Severity::Medium`.
/// - When `input.space_id` is `None`, emitted obstructions default to `space/defeasible`
///   matching [`DefeasibleEvaluator`].
pub trait DefeasibleComparator {
    /// Compares `input.left_theory` and `input.right_theory` over shared facts.
    fn compare(
        &self,
        input: &DefeasibleComparisonInput,
        options: &ArgumentationOptions,
    ) -> Result<DefeasibleComparisonReport>;
}

/// Helper building a deterministic `ReviewStatus::Unreviewed` obstruction for argumentation findings.
pub fn make_argumentation_obstruction(
    id: Id,
    space_id: &Id,
    summary: impl Into<String>,
    details: impl Into<String>,
    severity: Severity,
) -> Result<Obstruction> {
    let source = SourceRef::new(SourceKind::custom("analysis")?);
    let conf = Confidence::new(1.0)?;
    let prov = Provenance::new(source, conf).with_review_status(ReviewStatus::Unreviewed);
    let explanation = ObstructionExplanation::new(summary)?.with_details(details)?;
    Ok(Obstruction::new(
        id,
        space_id.clone(),
        ObstructionType::ConstraintUnsatisfied,
        explanation,
        severity,
        prov,
    ))
}

/// Helper returning a standard malformed-field error for argumentation validation.
#[must_use]
pub fn arg_error(field: &'static str, reason: impl Into<String>) -> CoreError {
    CoreError::MalformedField {
        field: field.to_owned(),
        reason: reason.into(),
    }
}
