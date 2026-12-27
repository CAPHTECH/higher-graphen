use super::common::LifecycleStatus;
use crate::text::normalize_required_text;
use crate::{CoreError, Id, Provenance, Result, ReviewStatus};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};

/// Lookup port supplying the review status of derivation premises.
pub trait PremiseStatusLookup {
    /// Returns the review status for `premise_id`, or `None` if unknown.
    fn premise_review_status(&self, premise_id: &Id) -> Option<ReviewStatus>;
}

impl PremiseStatusLookup for BTreeMap<Id, ReviewStatus> {
    fn premise_review_status(&self, premise_id: &Id) -> Option<ReviewStatus> {
        self.get(premise_id).copied()
    }
}

impl PremiseStatusLookup for HashMap<Id, ReviewStatus> {
    fn premise_review_status(&self, premise_id: &Id) -> Option<ReviewStatus> {
        self.get(premise_id).copied()
    }
}

impl<T: PremiseStatusLookup + ?Sized> PremiseStatusLookup for &T {
    fn premise_review_status(&self, premise_id: &Id) -> Option<ReviewStatus> {
        (**self).premise_review_status(premise_id)
    }
}

/// Inference verifier category for a derivation.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum VerifierKind {
    /// Human review validated the inference.
    HumanReview,
    /// Schema validation checked the inference.
    SchemaValidator,
    /// A proof checker validated the inference.
    ProofChecker,
    /// A test run checked the inference.
    TestRun,
    /// Static analysis checked the inference.
    StaticAnalysis,
    /// A custom engine checked the inference.
    CustomEngine,
}

/// Verifier used by a derivation.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Verifier {
    /// Verifier kind.
    pub kind: VerifierKind,
    /// Verifier reference, command, URL, or engine id.
    pub reference: String,
}

impl Verifier {
    /// Creates a verifier with a validated reference.
    pub fn new(kind: VerifierKind, reference: impl Into<String>) -> Result<Self> {
        Ok(Self {
            kind,
            reference: normalize_required_text("verifier.reference", reference)?,
        })
    }
}

/// Status of derivation verification.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum VerificationStatus {
    /// No verifier or review has checked the inference.
    Unverified,
    /// Machine verification succeeded.
    MachineChecked,
    /// Human review succeeded.
    HumanReviewed,
    /// Verification failed.
    Failed,
    /// Replaced by a later derivation.
    Superseded,
}

/// Derivation failure mode.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DerivationFailureMode {
    /// A required premise is missing.
    MissingPremise,
    /// The inference rule is invalid.
    InvalidRule,
    /// The rule is applied outside its scope.
    OutOfScopeRule,
    /// A witness contradicts the derivation.
    ContradictedByWitness,
    /// The derivation is circular.
    CircularDerivation,
    /// The conclusion jumps beyond the premises and rule.
    UnsupportedJump,
    /// The verifier could not be run.
    VerifierUnavailable,
    /// No failure is known.
    None,
}

/// Inference rule applied by a derivation.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct InferenceRule {
    /// Rule identifier.
    pub id: Id,
    /// Rule name.
    pub name: String,
    /// Contexts where the rule may be applied.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rule_scope_contexts: Vec<Id>,
    /// Interpretation package that owns the rule.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub interpretation_package: Option<Id>,
}

impl InferenceRule {
    /// Creates an inference rule with a validated name.
    pub fn new(id: Id, name: impl Into<String>) -> Result<Self> {
        Ok(Self {
            id,
            name: normalize_required_text("inference_rule.name", name)?,
            rule_scope_contexts: Vec::new(),
            interpretation_package: None,
        })
    }

    fn has_scope(&self) -> bool {
        !self.rule_scope_contexts.is_empty() || self.interpretation_package.is_some()
    }
}

/// Structured inference from premises to a conclusion.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Derivation {
    /// Derivation identifier.
    pub id: Id,
    /// Derived conclusion cell.
    pub conclusion: Id,
    /// Premise cells.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub premises: Vec<Id>,
    /// Inference rule applied.
    pub inference_rule: InferenceRule,
    /// Supporting warrants.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warrants: Vec<Id>,
    /// Premises explicitly excluded from the derivation.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub excluded_premises: Vec<Id>,
    /// Counterexample witnesses.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub counterexamples: Vec<Id>,
    /// Verifier used to check the derivation.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub verifier: Option<Verifier>,
    /// Verification state.
    pub verification_status: VerificationStatus,
    /// Known failure mode.
    pub failure_mode: DerivationFailureMode,
    /// Derivation provenance.
    pub provenance: Provenance,
    /// Review lifecycle state.
    pub review_status: LifecycleStatus,
    /// Weakest acceptance-strength review status among this derivation's premises, when recorded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub premise_review_floor: Option<ReviewStatus>,
}

impl Derivation {
    /// Creates an unverified derivation candidate.
    pub fn candidate(
        id: Id,
        conclusion: Id,
        premises: Vec<Id>,
        inference_rule: InferenceRule,
        provenance: Provenance,
    ) -> Self {
        Self {
            id,
            conclusion,
            premises,
            inference_rule,
            warrants: Vec::new(),
            excluded_premises: Vec::new(),
            counterexamples: Vec::new(),
            verifier: None,
            verification_status: VerificationStatus::Unverified,
            failure_mode: DerivationFailureMode::None,
            provenance,
            review_status: LifecycleStatus::Candidate,
            premise_review_floor: None,
        }
    }

    /// Returns this derivation with the supplied premise review floor.
    pub fn with_premise_review_floor(mut self, floor: ReviewStatus) -> Self {
        self.premise_review_floor = Some(floor);
        self
    }

    /// Computes the weakest acceptance-strength review status across `self.premises`.
    ///
    /// Contract:
    /// - Uses explicit acceptance-strength rank:
    ///   `Rejected < Candidate < Unreviewed < Reviewed < Accepted`
    ///   (NOT `ReviewStatus`'s derived `Ord`, where `Reviewed < Rejected`).
    /// - Rejects empty `self.premises` with `CoreError::MalformedField` on field `"premises"`.
    /// - Rejects any premise whose status is `None` in `premises` with
    ///   `CoreError::MalformedField` on field `"premises"`.
    pub fn compute_premise_review_floor(
        &self,
        premises: &dyn PremiseStatusLookup,
    ) -> Result<ReviewStatus> {
        let Some((first, rest)) = self.premises.split_first() else {
            return Err(CoreError::malformed_field(
                "premises",
                "derivation requires at least one premise to compute review floor",
            ));
        };
        let mut floor = lookup_premise_status(premises, first)?;
        for premise_id in rest {
            let status = lookup_premise_status(premises, premise_id)?;
            if review_status_rank(status) < review_status_rank(floor) {
                floor = status;
            }
        }
        Ok(floor)
    }

    /// Validates conditions required before treating the derivation as accepted.
    ///
    /// Contract:
    /// - Validates `self.provenance.validate()?`.
    /// - Rejects `self.premise_review_floor` when `Some(status)` and `status != ReviewStatus::Accepted`
    ///   with `CoreError::MalformedField` on field `"premise_review_floor"`.
    /// - Enforces non-empty, non-circular premises (the conclusion cannot appear in `premises`),
    ///   scoped inference rule, no unresolved failure mode, no unresolved counterexamples,
    ///   `MachineChecked` or `HumanReviewed` verification status, and a verifier or explicit
    ///   accepted review on provenance.
    pub fn validate_acceptance(&self) -> Result<()> {
        self.validate_provenance_and_floor()?;
        self.validate_premises()?;
        if !self.inference_rule.has_scope() {
            return Err(CoreError::malformed_field(
                "inference_rule.rule_scope",
                "accepted derivation requires a scoped inference rule",
            ));
        }
        if self.failure_mode != DerivationFailureMode::None {
            return Err(CoreError::malformed_field(
                "failure_mode",
                "accepted derivation requires no unresolved failure mode",
            ));
        }
        if !self.counterexamples.is_empty() {
            return Err(CoreError::malformed_field(
                "counterexamples",
                "accepted derivation cannot have unresolved counterexamples",
            ));
        }
        match self.verification_status {
            VerificationStatus::MachineChecked | VerificationStatus::HumanReviewed => {}
            _ => {
                return Err(CoreError::malformed_field(
                    "verification_status",
                    "accepted derivation requires machine_checked or human_reviewed status",
                ));
            }
        }
        if self.verifier.is_none() && self.provenance.review_status != ReviewStatus::Accepted {
            return Err(CoreError::malformed_field(
                "verifier",
                "accepted derivation requires verifier or explicit accepted review",
            ));
        }
        Ok(())
    }

    /// Validates acceptance conditions together with every premise's review status.
    ///
    /// Contract:
    /// - Calls `self.validate_acceptance()?` (which validates provenance and rejects non-`Accepted`
    ///   `premise_review_floor`).
    /// - Rejects empty `self.premises` with `CoreError::MalformedField` on field `"premises"`.
    /// - Rejects any unknown premise (lookup returns `None`) with `CoreError::MalformedField`
    ///   on field `"premises"`.
    /// - Rejects any premise whose review status is not `ReviewStatus::Accepted` with
    ///   `CoreError::MalformedField` on field `"premises"`.
    pub fn validate_acceptance_with(&self, premises: &dyn PremiseStatusLookup) -> Result<()> {
        self.validate_acceptance()?;
        let floor = self.compute_premise_review_floor(premises)?;
        if floor != ReviewStatus::Accepted {
            return Err(CoreError::malformed_field(
                "premises",
                "accepted derivation requires all premises to have accepted review status",
            ));
        }
        Ok(())
    }

    fn validate_provenance_and_floor(&self) -> Result<()> {
        self.provenance.validate()?;
        if let Some(floor) = self.premise_review_floor {
            if floor != ReviewStatus::Accepted {
                return Err(CoreError::malformed_field(
                    "premise_review_floor",
                    "accepted derivation requires an accepted premise_review_floor",
                ));
            }
        }
        Ok(())
    }

    fn validate_premises(&self) -> Result<()> {
        if self.premises.is_empty() {
            return Err(CoreError::malformed_field(
                "premises",
                "accepted derivation requires at least one premise",
            ));
        }
        if self
            .premises
            .iter()
            .any(|premise| premise == &self.conclusion)
        {
            return Err(CoreError::malformed_field(
                "premises",
                "derivation cannot include its own conclusion as a premise",
            ));
        }
        Ok(())
    }
}

fn lookup_premise_status(
    premises: &dyn PremiseStatusLookup,
    premise_id: &Id,
) -> Result<ReviewStatus> {
    premises.premise_review_status(premise_id).ok_or_else(|| {
        CoreError::malformed_field(
            "premises",
            format!("unknown premise review status for '{premise_id}'"),
        )
    })
}

fn review_status_rank(status: ReviewStatus) -> u8 {
    match status {
        ReviewStatus::Rejected => 0,
        ReviewStatus::Candidate => 1,
        ReviewStatus::Unreviewed => 2,
        ReviewStatus::Reviewed => 3,
        ReviewStatus::Accepted => 4,
    }
}
