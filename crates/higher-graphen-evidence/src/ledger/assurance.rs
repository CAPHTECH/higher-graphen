//! Fail-closed assurance lattice evaluator over [`LedgerEvidenceRecord`] sets.

use super::model::{
    AssuranceTier, EvidenceVerdict, FreshnessState, LedgerEvidenceRecord, VerificationScope,
    WatermarkRole,
};
use higher_graphen_core::Id;
use serde::{Deserialize, Serialize};
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};

/// One subject cell evaluated by [`evaluate_assurance`].
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AssuranceSubject {
    /// Subject cell identifier.
    pub cell_id: Id,
    /// Human-readable display label.
    pub label: String,
    /// True when static test reachability covers this subject.
    pub static_tested: bool,
    /// Shared scope identifiers (for example, spec or file IDs) checked against active violations.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scope_ids: Vec<Id>,
}

/// Policy configuration controlling fail-closed watermark checks and snapshot precedence.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AssuranceEvalConfig {
    /// When true, proof records without watermarks are treated as stale.
    pub require_watermarks_for_proofs: bool,
    /// When true, coverage snapshot and trace records without watermarks are treated as stale.
    pub require_watermarks_for_dynamic: bool,
    /// Evidence `kind` values preferred on timestamp ties during snapshot selection.
    pub preferred_snapshot_kinds: BTreeSet<String>,
}

impl Default for AssuranceEvalConfig {
    fn default() -> Self {
        let mut preferred = BTreeSet::new();
        preferred.insert("coverage".to_owned());
        Self {
            require_watermarks_for_proofs: true,
            require_watermarks_for_dynamic: true,
            preferred_snapshot_kinds: preferred,
        }
    }
}

/// Compact per-tier assurance counts across all evaluated subjects.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct AssuranceCounts {
    /// Total number of evaluated subjects.
    pub total_subjects: usize,
    /// Subjects with fresh non-violated unbounded proof backing.
    pub unbounded_proof: usize,
    /// Subjects with fresh non-violated bounded check backing.
    pub bounded_check: usize,
    /// Subjects observed by fresh dynamic execution or winning coverage snapshots.
    pub executed: usize,
    /// Subjects covered only by static test reachability.
    pub static_tested: usize,
    /// Subjects lacking fresh proofs, dynamic hits, or static test reachability.
    pub unverified: usize,
    /// Subjects with a stale proof/violation record not superseded by a fresh proof.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub stale_proofs: usize,
    /// Subjects blocked by a fresh direct or scope-propagated violation.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub violated_proofs: usize,
}

impl AssuranceCounts {
    /// Renders one compact summary line for CLI or MCP outputs.
    #[must_use]
    pub fn compact_line(&self) -> String {
        let mut line = format!(
            "assurance: unbounded_proof={} bounded_check={} executed={} static_tested={} unverified={} (total={})",
            self.unbounded_proof,
            self.bounded_check,
            self.executed,
            self.static_tested,
            self.unverified,
            self.total_subjects
        );
        if self.stale_proofs > 0 || self.violated_proofs > 0 {
            line.push_str(&format!(
                " | stale_proofs={} violated_proofs={}",
                self.stale_proofs, self.violated_proofs
            ));
        }
        line
    }

    fn record(&mut self, tier: AssuranceTier) {
        self.total_subjects += 1;
        match tier {
            AssuranceTier::UnboundedProof => self.unbounded_proof += 1,
            AssuranceTier::BoundedCheck => self.bounded_check += 1,
            AssuranceTier::Executed => self.executed += 1,
            AssuranceTier::StaticTested => self.static_tested += 1,
            AssuranceTier::Unverified => self.unverified += 1,
        }
    }
}

/// Per-subject assurance evaluation result.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct SymbolAssuranceEntry {
    /// Evaluated subject cell identifier.
    pub cell_id: Id,
    /// Display label.
    pub label: String,
    /// Highest valid assurance tier after freshness and violation gates.
    pub tier: AssuranceTier,
    /// Distinct evidence kinds referencing this subject.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub evidence_kinds: Vec<String>,
    /// True when a stale proof/violation targeted this subject and no fresh proof holds.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub stale_proof: bool,
    /// True when a fresh direct or scope-propagated violation blocks proof tiers.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub violated_proof: bool,
}

/// Full output of [`evaluate_assurance`].
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct AssuranceReport {
    /// Aggregate counts across evaluated subjects.
    pub counts: AssuranceCounts,
    /// Per-subject assurance entries in input order.
    pub entries: Vec<SymbolAssuranceEntry>,
}

#[derive(Default)]
struct SubjectSignals {
    best_proof: Option<AssuranceTier>,
    dynamic: bool,
    direct_stale: bool,
    direct_violated: bool,
    kinds: BTreeSet<String>,
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

fn requires_watermark(record: &LedgerEvidenceRecord, config: &AssuranceEvalConfig) -> bool {
    match record.scope {
        VerificationScope::UnboundedProof | VerificationScope::BoundedCheck => {
            config.require_watermarks_for_proofs
        }
        VerificationScope::CoverageSnapshot | VerificationScope::ExecutionTrace => {
            config.require_watermarks_for_dynamic
        }
        VerificationScope::Unspecified if record.verdict == EvidenceVerdict::Violated => {
            config.require_watermarks_for_proofs
        }
        _ => false,
    }
}

/// Evaluates the three-state freshness of `record` against `current_digests`.
///
/// Fails closed: when `config` requires watermarks for `record`, at least one
/// [`WatermarkRole::Required`] watermark must be present and match; mismatches on
/// [`WatermarkRole::ContextHint`] yield [`FreshnessState::ContextChanged`].
#[must_use]
pub fn evaluate_record_freshness(
    record: &LedgerEvidenceRecord,
    current_digests: &BTreeMap<String, String>,
    config: &AssuranceEvalConfig,
) -> FreshnessState {
    let mut required_count = 0usize;
    let mut context_changed = false;
    for wm in &record.watermarks {
        let matches = current_digests.get(&wm.key).map(String::as_str) == Some(wm.digest.as_str());
        match wm.role {
            WatermarkRole::Required => {
                required_count += 1;
                if !matches {
                    return FreshnessState::Stale;
                }
            }
            WatermarkRole::ContextHint => {
                if !matches {
                    context_changed = true;
                }
            }
        }
    }
    if required_count == 0 && requires_watermark(record, config) {
        return FreshnessState::Stale;
    }
    if context_changed {
        FreshnessState::ContextChanged
    } else {
        FreshnessState::Fresh
    }
}

/// Returns `true` when `record` evaluates to [`FreshnessState::Fresh`].
///
/// Both [`FreshnessState::Stale`] and [`FreshnessState::ContextChanged`] fail closed.
#[must_use]
pub fn is_record_fresh(
    record: &LedgerEvidenceRecord,
    current_digests: &BTreeMap<String, String>,
    config: &AssuranceEvalConfig,
) -> bool {
    evaluate_record_freshness(record, current_digests, config) == FreshnessState::Fresh
}

/// Selects the winning coverage snapshot per subject using fail-closed tie-breaking.
///
/// Precedence: newest `recorded_at`, then membership in `preferred_kinds`, then lower
/// `observation_count` (so `0` beats positive hits on an exact timestamp/kind tie), then
/// lexicographically smaller `(kind, evidence_id, watermarks)` for strict permutation
/// invariance.
#[must_use]
pub fn select_latest_coverage_snapshots<'a>(
    records: &'a [LedgerEvidenceRecord],
    preferred_kinds: &BTreeSet<String>,
) -> BTreeMap<Id, (&'a LedgerEvidenceRecord, u64)> {
    let mut best: BTreeMap<Id, (&'a LedgerEvidenceRecord, u64)> = BTreeMap::new();
    for rec in records {
        if rec.scope != VerificationScope::CoverageSnapshot
            || rec.verdict != EvidenceVerdict::Observed
        {
            continue;
        }
        let count = rec.observation_count.unwrap_or(0);
        let cand_key = (
            rec.recorded_at,
            preferred_kinds.contains(&rec.kind),
            Reverse(count),
            Reverse(rec.kind.as_str()),
            Reverse(rec.evidence_id.as_str()),
            Reverse(&rec.watermarks),
        );
        let replace = match best.get(&rec.subject_cell_id) {
            None => true,
            Some((cur, cur_count)) => {
                let cur_key = (
                    cur.recorded_at,
                    preferred_kinds.contains(&cur.kind),
                    Reverse(*cur_count),
                    Reverse(cur.kind.as_str()),
                    Reverse(cur.evidence_id.as_str()),
                    Reverse(&cur.watermarks),
                );
                cand_key > cur_key
            }
        };
        if replace {
            best.insert(rec.subject_cell_id.clone(), (rec, count));
        }
    }
    best
}

fn proof_tier_for_scope(scope: VerificationScope) -> Option<AssuranceTier> {
    match scope {
        VerificationScope::UnboundedProof => Some(AssuranceTier::UnboundedProof),
        VerificationScope::BoundedCheck => Some(AssuranceTier::BoundedCheck),
        _ => None,
    }
}

fn apply_violation_records(
    records: &[LedgerEvidenceRecord],
    current_digests: &BTreeMap<String, String>,
    config: &AssuranceEvalConfig,
    signals: &mut BTreeMap<Id, SubjectSignals>,
    violated_scopes: &mut BTreeSet<Id>,
) {
    for rec in records {
        if rec.verdict != EvidenceVerdict::Violated {
            continue;
        }
        let entry = signals.entry(rec.subject_cell_id.clone()).or_default();
        entry.kinds.insert(rec.kind.clone());
        if is_record_fresh(rec, current_digests, config) {
            entry.direct_violated = true;
            violated_scopes.insert(rec.subject_cell_id.clone());
            for scope_id in &rec.propagation_scopes {
                violated_scopes.insert(scope_id.clone());
            }
        } else {
            entry.direct_stale = true;
        }
    }
}

fn apply_proof_records(
    records: &[LedgerEvidenceRecord],
    current_digests: &BTreeMap<String, String>,
    config: &AssuranceEvalConfig,
    signals: &mut BTreeMap<Id, SubjectSignals>,
) {
    for rec in records {
        if rec.verdict != EvidenceVerdict::Verified {
            continue;
        }
        let Some(tier) = proof_tier_for_scope(rec.scope) else {
            continue;
        };
        let entry = signals.entry(rec.subject_cell_id.clone()).or_default();
        entry.kinds.insert(rec.kind.clone());
        if is_record_fresh(rec, current_digests, config) {
            if entry.best_proof.map_or(true, |prev| tier > prev) {
                entry.best_proof = Some(tier);
            }
        } else {
            entry.direct_stale = true;
        }
    }
}

fn apply_dynamic_records(
    records: &[LedgerEvidenceRecord],
    current_digests: &BTreeMap<String, String>,
    config: &AssuranceEvalConfig,
    signals: &mut BTreeMap<Id, SubjectSignals>,
) {
    let winners = select_latest_coverage_snapshots(records, &config.preferred_snapshot_kinds);
    for (rec, count) in winners.into_values() {
        let entry = signals.entry(rec.subject_cell_id.clone()).or_default();
        entry.kinds.insert(rec.kind.clone());
        if count > 0 && is_record_fresh(rec, current_digests, config) {
            entry.dynamic = true;
        }
    }
    for rec in records {
        if rec.scope != VerificationScope::ExecutionTrace
            || rec.verdict != EvidenceVerdict::Observed
        {
            continue;
        }
        if rec.observation_count.unwrap_or(1) == 0 || !is_record_fresh(rec, current_digests, config)
        {
            continue;
        }
        mark_dynamic(signals, &rec.subject_cell_id, &rec.kind);
        if let Some(target) = &rec.target_cell_id {
            mark_dynamic(signals, target, &rec.kind);
        }
    }
}

fn mark_dynamic(signals: &mut BTreeMap<Id, SubjectSignals>, cell_id: &Id, kind: &str) {
    let entry = signals.entry(cell_id.clone()).or_default();
    entry.dynamic = true;
    entry.kinds.insert(kind.to_owned());
}

fn resolve_subject_entry(
    subject: &AssuranceSubject,
    signals: &BTreeMap<Id, SubjectSignals>,
    violated_scopes: &BTreeSet<Id>,
) -> SymbolAssuranceEntry {
    let sig = signals.get(&subject.cell_id);
    let mut tier = if subject.static_tested {
        AssuranceTier::StaticTested
    } else {
        AssuranceTier::Unverified
    };
    let propagated = subject
        .scope_ids
        .iter()
        .any(|sid| violated_scopes.contains(sid));
    let violated_proof = sig.is_some_and(|s| s.direct_violated) || propagated;
    let mut evidence_kinds = Vec::new();
    if let Some(s) = sig {
        evidence_kinds = s.kinds.iter().cloned().collect();
        if s.dynamic && tier < AssuranceTier::Executed {
            tier = AssuranceTier::Executed;
        }
        if !violated_proof {
            if let Some(pt) = s.best_proof {
                tier = tier.max(pt);
            }
        }
    }
    let stale_proof = sig.is_some_and(|s| s.direct_stale) && tier < AssuranceTier::BoundedCheck;
    SymbolAssuranceEntry {
        cell_id: subject.cell_id.clone(),
        label: subject.label.clone(),
        tier,
        evidence_kinds,
        stale_proof,
        violated_proof,
    }
}

/// Evaluates fail-closed assurance tiers across `subjects` using `records` and `current_digests`.
#[must_use]
pub fn evaluate_assurance(
    subjects: &[AssuranceSubject],
    records: &[LedgerEvidenceRecord],
    current_digests: &BTreeMap<String, String>,
    config: &AssuranceEvalConfig,
) -> AssuranceReport {
    let mut signals: BTreeMap<Id, SubjectSignals> = BTreeMap::new();
    let mut violated_scopes: BTreeSet<Id> = BTreeSet::new();

    apply_violation_records(
        records,
        current_digests,
        config,
        &mut signals,
        &mut violated_scopes,
    );
    apply_proof_records(records, current_digests, config, &mut signals);
    apply_dynamic_records(records, current_digests, config, &mut signals);

    let mut counts = AssuranceCounts::default();
    let mut entries = Vec::with_capacity(subjects.len());
    for subject in subjects {
        let entry = resolve_subject_entry(subject, &signals, &violated_scopes);
        if entry.stale_proof {
            counts.stale_proofs += 1;
        }
        if entry.violated_proof {
            counts.violated_proofs += 1;
        }
        counts.record(entry.tier);
        entries.push(entry);
    }
    AssuranceReport { counts, entries }
}
