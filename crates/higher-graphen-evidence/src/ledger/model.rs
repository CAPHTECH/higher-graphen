//! Domain-neutral data model for persisted evidence ledger entries and assurance tiers.

use higher_graphen_core::{Confidence, CoreError, Id, Result, ReviewStatus};
use serde::{Deserialize, Serialize};
use std::str::FromStr;

fn malformed(field: &str, reason: impl Into<String>) -> CoreError {
    CoreError::MalformedField {
        field: field.to_owned(),
        reason: reason.into(),
    }
}

fn parse_err(target: &str, value: &str, reason: &str) -> CoreError {
    CoreError::ParseFailure {
        target: target.to_owned(),
        value: value.to_owned(),
        reason: reason.to_owned(),
    }
}

fn normalize_nonempty(field: &str, raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(malformed(field, "must not be empty"));
    }
    Ok(trimmed.to_owned())
}

/// Normalized outcome verdict recorded by an evidence producer.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceVerdict {
    /// Formal proof or check established the target property within its declared scope.
    Verified,
    /// A counterexample or failing check refuted the target property.
    Violated,
    /// Runtime or static observation recorded without proving a specification property.
    Observed,
    /// Outcome was inconclusive, timed out, or unclassifiable.
    Unknown,
}

impl EvidenceVerdict {
    /// Stable lower snake case string representation.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Verified => "verified",
            Self::Violated => "violated",
            Self::Observed => "observed",
            Self::Unknown => "unknown",
        }
    }
}

impl FromStr for EvidenceVerdict {
    type Err = CoreError;

    fn from_str(value: &str) -> Result<Self> {
        match value {
            "verified" => Ok(Self::Verified),
            "violated" => Ok(Self::Violated),
            "observed" => Ok(Self::Observed),
            "unknown" => Ok(Self::Unknown),
            other => Err(parse_err(
                "evidence_verdict",
                other,
                "expected verified, violated, observed, or unknown",
            )),
        }
    }
}

/// Verification scope describing how strongly an evidence record backs a subject.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum VerificationScope {
    /// Unbounded proof (for example, k-induction or theorem proving).
    UnboundedProof,
    /// Bounded model check up to a finite step limit.
    BoundedCheck,
    /// Snapshot of dynamic coverage counts (for example, LCOV or coverage reports).
    CoverageSnapshot,
    /// Observed dynamic execution trace event or aggregated call edge.
    ExecutionTrace,
    /// Static test reachability observation.
    StaticReach,
    /// Unspecified or legacy scope (never promoted to proof tiers).
    Unspecified,
}

impl VerificationScope {
    /// Stable lower snake case string representation.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::UnboundedProof => "unbounded_proof",
            Self::BoundedCheck => "bounded_check",
            Self::CoverageSnapshot => "coverage_snapshot",
            Self::ExecutionTrace => "execution_trace",
            Self::StaticReach => "static_reach",
            Self::Unspecified => "unspecified",
        }
    }
}

impl FromStr for VerificationScope {
    type Err = CoreError;

    fn from_str(value: &str) -> Result<Self> {
        match value {
            "unbounded_proof" => Ok(Self::UnboundedProof),
            "bounded_check" => Ok(Self::BoundedCheck),
            "coverage_snapshot" => Ok(Self::CoverageSnapshot),
            "execution_trace" => Ok(Self::ExecutionTrace),
            "static_reach" => Ok(Self::StaticReach),
            "unspecified" => Ok(Self::Unspecified),
            other => Err(parse_err(
                "verification_scope",
                other,
                "expected unbounded_proof, bounded_check, coverage_snapshot, execution_trace, static_reach, or unspecified",
            )),
        }
    }
}

/// Strict total order of per-subject verification assurance tiers.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AssuranceTier {
    /// No fresh proof, dynamic execution observation, or static test reach exists.
    Unverified,
    /// Reached statically by at least one test or verification harness.
    StaticTested,
    /// Observed by fresh dynamic coverage (`count > 0`) or execution trace.
    Executed,
    /// Backed by a fresh non-violated bounded check.
    BoundedCheck,
    /// Backed by a fresh non-violated unbounded proof.
    UnboundedProof,
}

impl AssuranceTier {
    /// Stable lower snake case string representation.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Unverified => "unverified",
            Self::StaticTested => "static_tested",
            Self::Executed => "executed",
            Self::BoundedCheck => "bounded_check",
            Self::UnboundedProof => "unbounded_proof",
        }
    }
}

/// Role controlling how a [`Watermark`] mismatch affects freshness evaluation.
#[derive(
    Clone, Copy, Debug, Default, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize,
)]
#[serde(rename_all = "snake_case")]
pub enum WatermarkRole {
    /// Mismatch or absence marks the record [`FreshnessState::Stale`].
    #[default]
    Required,
    /// Mismatch or absence marks the record [`FreshnessState::ContextChanged`] when all required watermarks match.
    ContextHint,
}

impl WatermarkRole {
    /// Stable lower snake case string representation.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Required => "required",
            Self::ContextHint => "context_hint",
        }
    }
}

/// Three-state freshness verdict for an evidence record against current artifact digests.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FreshnessState {
    /// All required and context-hint watermarks match current digests.
    Fresh,
    /// All required watermarks match, but at least one context-hint watermark changed or is missing.
    ContextChanged,
    /// Required watermarks are missing (when required) or at least one required watermark mismatched.
    Stale,
}

impl FreshnessState {
    /// Stable lower snake case string representation.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Fresh => "fresh",
            Self::ContextChanged => "context_changed",
            Self::Stale => "stale",
        }
    }
}

/// Content digest watermark anchoring an evidence record to a specific artifact version.
#[derive(Clone, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Watermark {
    /// Stable artifact key (for example, a relative path or logical anchor key).
    pub key: String,
    /// Recorded digest value (for example, lowercase hex SHA-256).
    pub digest: String,
    /// Freshness role; defaults to [`WatermarkRole::Required`] for backwards compatibility.
    #[serde(default)]
    pub role: WatermarkRole,
}

impl Watermark {
    /// Creates a validated required watermark ensuring both `key` and `digest` are non-empty.
    pub fn new(key: impl AsRef<str>, digest: impl AsRef<str>) -> Result<Self> {
        Ok(Self {
            key: normalize_nonempty("watermark.key", key.as_ref())?,
            digest: normalize_nonempty("watermark.digest", digest.as_ref())?,
            role: WatermarkRole::Required,
        })
    }

    /// Creates a validated context-hint watermark (mismatches report [`FreshnessState::ContextChanged`]).
    pub fn context_hint(key: impl AsRef<str>, digest: impl AsRef<str>) -> Result<Self> {
        Ok(Self {
            key: normalize_nonempty("watermark.key", key.as_ref())?,
            digest: normalize_nonempty("watermark.digest", digest.as_ref())?,
            role: WatermarkRole::ContextHint,
        })
    }

    /// Validates that both `key` and `digest` remain non-empty after trimming.
    pub fn validate(&self) -> Result<()> {
        normalize_nonempty("watermark.key", &self.key)?;
        normalize_nonempty("watermark.digest", &self.digest)?;
        Ok(())
    }
}

/// Domain-neutral persisted evidence record anchored to a cell within a space.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct LedgerEvidenceRecord {
    /// Unique identifier of this evidence record within its owning space.
    pub evidence_id: String,
    /// Owning space identifier.
    pub space_id: Id,
    /// Producer or format kind (for example, `"xiryu"`, `"coverage"`, `"lcov"`, `"trace"`).
    pub kind: String,
    /// Primary subject cell identifier that this evidence evaluates or observes.
    pub subject_cell_id: Id,
    /// Optional secondary target cell identifier (for example, callee or hit target).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_cell_id: Option<Id>,
    /// Normalized verdict of the evidence record.
    pub verdict: EvidenceVerdict,
    /// Strength/category scope of the evidence record.
    pub scope: VerificationScope,
    /// Validated confidence score (`0.0..=1.0`).
    pub confidence: Confidence,
    /// Optional hit or observation count (used for snapshot/trace freshness and tie-breaking).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub observation_count: Option<u64>,
    /// Review status; defaults to [`ReviewStatus::Unreviewed`] and is never auto-accepted.
    pub review_status: ReviewStatus,
    /// Source URI or relative path from which the record originated.
    pub source_uri: String,
    /// Logical timestamp used for latest-wins snapshot selection.
    pub recorded_at: i64,
    /// Artifact digest watermarks checked during fail-closed freshness evaluation.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub watermarks: Vec<Watermark>,
    /// Shared scope identifiers (for example, spec or file IDs) for violation propagation.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub propagation_scopes: Vec<Id>,
    /// Optional opaque JSON witness payload preserved for downstream inspection.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub witness_json: Option<String>,
}

impl LedgerEvidenceRecord {
    /// Creates a new validated record strictly initialized to [`ReviewStatus::Unreviewed`].
    #[allow(clippy::too_many_arguments)]
    pub fn unreviewed(
        evidence_id: impl AsRef<str>,
        space_id: Id,
        kind: impl AsRef<str>,
        subject_cell_id: Id,
        verdict: EvidenceVerdict,
        scope: VerificationScope,
        confidence: Confidence,
        source_uri: impl AsRef<str>,
        recorded_at: i64,
    ) -> Result<Self> {
        let record = Self {
            evidence_id: normalize_nonempty("evidence_id", evidence_id.as_ref())?,
            space_id,
            kind: normalize_nonempty("kind", kind.as_ref())?,
            subject_cell_id,
            target_cell_id: None,
            verdict,
            scope,
            confidence,
            observation_count: None,
            review_status: ReviewStatus::Unreviewed,
            source_uri: normalize_nonempty("source_uri", source_uri.as_ref())?,
            recorded_at,
            watermarks: Vec::new(),
            propagation_scopes: Vec::new(),
            witness_json: None,
        };
        Ok(record)
    }

    /// Attaches a secondary target cell identifier.
    #[must_use]
    pub fn with_target_cell_id(mut self, target_cell_id: Id) -> Self {
        self.target_cell_id = Some(target_cell_id);
        self
    }

    /// Attaches an observation or hit count.
    #[must_use]
    pub fn with_observation_count(mut self, count: u64) -> Self {
        self.observation_count = Some(count);
        self
    }

    /// Attaches artifact digest watermarks for freshness checking.
    #[must_use]
    pub fn with_watermarks(mut self, watermarks: Vec<Watermark>) -> Self {
        self.watermarks = watermarks;
        self
    }

    /// Attaches shared scope identifiers across which fresh violations propagate.
    #[must_use]
    pub fn with_propagation_scopes(mut self, scopes: Vec<Id>) -> Self {
        self.propagation_scopes = scopes;
        self
    }

    /// Attaches an opaque JSON witness string.
    #[must_use]
    pub fn with_witness_json(mut self, witness_json: impl Into<String>) -> Self {
        self.witness_json = Some(witness_json.into());
        self
    }

    /// Overrides the review status explicitly (callers own review authorization).
    #[must_use]
    pub fn with_review_status(mut self, review_status: ReviewStatus) -> Self {
        self.review_status = review_status;
        self
    }

    /// Validates all non-empty string fields and watermarks.
    pub fn validate(&self) -> Result<()> {
        normalize_nonempty("evidence_id", &self.evidence_id)?;
        normalize_nonempty("kind", &self.kind)?;
        normalize_nonempty("source_uri", &self.source_uri)?;
        for wm in &self.watermarks {
            wm.validate()?;
        }
        Ok(())
    }
}

/// Optional filters for listing persisted [`LedgerEvidenceRecord`] entries in a space.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct EvidenceQuery {
    /// Filter by exact evidence `kind`.
    pub kind: Option<String>,
    /// Filter by exact `subject_cell_id`.
    pub subject_cell_id: Option<Id>,
    /// Filter by exact `verdict`.
    pub verdict: Option<EvidenceVerdict>,
    /// Filter by exact `scope`.
    pub scope: Option<VerificationScope>,
}
