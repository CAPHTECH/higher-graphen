//! SQLite-backed stateful multi-turn reasoning sessions with hypothesis branching,
//! deterministic multi-primitive verification, VOI questioning, AGM belief revision,
//! and explicit human review promotion boundaries.

use crate::{RuntimeError, RuntimeResult};
use higher_graphen_core::{Id, ReviewStatus};
use higher_graphen_reasoning::{
    completion::CompletionReviewDecision,
    constraint::{
        solve_difference_constraints, DifferenceConstraint, DifferenceReport, DifferenceSystem,
    },
    deontic::{
        check_deontic_norms, revise_belief_base, BeliefBase, BeliefItem, DeonticContext,
        DeonticNorm, DeonticReport, RevisionOperation, RevisionReport,
    },
    sat::{
        enumerate_mcs, extract_mus, solve_cnf, CnfClause, CnfFormula, McsReport, MusReport,
        SatOptions, SatReport, SatVerdict,
    },
    uncertainty::{
        score_multi_claim_information_gain, InformationGainOptions,
        MultiClaimInformationGainReport, ObservationAction, UncertaintyState,
    },
};
use higher_graphen_store_sqlite::{
    EvidenceHistoryEntry, ResolutionHistoryEntry, SessionReviewRow, SqliteSpaceStore,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// Artifact kind stored inside a [`SessionState`].
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionItemKind {
    /// Entrenchment/version-ordered AGM belief item.
    Belief,
    /// Conditional deontic norm (`O`/`P`/`F`).
    Norm,
    /// Propositional CNF clause.
    Clause,
    /// Exact integer difference constraint (`lhs - rhs <= bound`).
    DiffConstraint,
    /// Claim uncertainty state for VOI ranking.
    UncertaintyClaim,
    /// Candidate observation action for VOI ranking.
    VoiAction,
}

/// Persisted state snapshot for one branch of a reasoning session.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SessionState {
    /// Belief base items managed by AGM revision.
    #[serde(default)]
    pub beliefs: Vec<BeliefItem>,
    /// Deontic norms checked for conflicts.
    #[serde(default)]
    pub norms: Vec<DeonticNorm>,
    /// Propositional CNF clauses.
    #[serde(default)]
    pub clauses: Vec<CnfClause>,
    /// Difference constraints.
    #[serde(default)]
    pub diff_constraints: Vec<DifferenceConstraint>,
    /// Claim uncertainty records for VOI.
    #[serde(default)]
    pub claims: Vec<UncertaintyState>,
    /// Candidate observation actions for VOI.
    #[serde(default)]
    pub voi_actions: Vec<ObservationAction>,
    /// Explicit review status per asserted item ID (`Unreviewed` until reviewed).
    #[serde(default)]
    pub item_reviews: BTreeMap<Id, ReviewStatus>,
    /// Provenance note per asserted item ID.
    #[serde(default)]
    pub provenance: BTreeMap<Id, String>,
}

/// Verification summary across all populated engines in a session branch.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SessionVerifyReport {
    /// Branch verified.
    pub branch: String,
    /// Snapshot sequence verified.
    pub seq: i64,
    /// `"consistent"` or `"obstructed"`.
    pub status: String,
    /// Total obstruction count across active checks.
    pub obstruction_count: usize,
    /// Deontic norm check output when norms are present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deontic: Option<DeonticReport>,
    /// SAT solver report when clauses are present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sat: Option<SatReport>,
    /// MUS report when clauses are UNSAT.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sat_mus: Option<MusReport>,
    /// Unreviewed MCS repairs when clauses are UNSAT.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sat_mcs: Option<McsReport>,
    /// Difference constraint solver output when constraints are present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub difference: Option<DifferenceReport>,
}

/// Branch comparison report showing added/removed item IDs and review status changes.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SessionDiffReport {
    /// Source branch name.
    pub from_branch: String,
    /// Target branch name.
    pub to_branch: String,
    /// Item IDs present only in `to_branch`.
    pub added_item_ids: Vec<Id>,
    /// Item IDs present only in `from_branch`.
    pub removed_item_ids: Vec<Id>,
    /// Item IDs whose review status changed between branches.
    pub review_status_changes: Vec<String>,
}

/// Exported full snapshot bundle for one session branch.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SessionExportReport {
    /// Session identifier.
    pub session_id: String,
    /// Exported branch name.
    pub branch: String,
    /// Latest snapshot sequence number on `branch`.
    pub seq: i64,
    /// Current branch state.
    pub state: SessionState,
    /// All branches and their latest sequence numbers.
    pub branches: Vec<(String, i64)>,
    /// Explicit review audit log recorded on `branch`.
    pub reviews: Vec<SessionReviewRow>,
}

/// Manager driving SQLite-persisted stateful reasoning sessions.
pub struct SessionManager {
    store: SqliteSpaceStore,
}

impl SessionManager {
    /// Opens or creates the SQLite database backing reasoning sessions at `path`.
    pub fn open(path: impl AsRef<Path>) -> RuntimeResult<Self> {
        let store = SqliteSpaceStore::open(path)?;
        Ok(Self { store })
    }

    /// Creates a new session with an empty `main` branch (`seq = 1`).
    pub fn create(&self, session_id: &str, note: &str) -> RuntimeResult<i64> {
        let initial = encode_state(&SessionState::default())?;
        self.store
            .session_create(session_id, "main", &initial, note)?;
        Ok(1)
    }

    /// Atomically asserts an item onto `branch` (or active branch), enforcing
    /// `ReviewStatus::Unreviewed` inside a `BEGIN IMMEDIATE` transaction.
    pub fn assert_item(
        &self,
        session_id: &str,
        branch: Option<&str>,
        item_id: Id,
        kind: SessionItemKind,
        payload: Value,
        provenance: &str,
    ) -> RuntimeResult<i64> {
        let (seq, ()) =
            self.store
                .session_update_branch(session_id, branch, |br, _cur_seq, raw| {
                    let encoded =
                        build_assert_payload(br, raw, &item_id, kind, payload, provenance)?;
                    Ok::<_, RuntimeError>((encoded, format!("assert:{item_id}"), ()))
                })?;
        Ok(seq)
    }

    /// Asserts an item using optimistic concurrency (`expected_seq` CAS check).
    #[allow(clippy::too_many_arguments)]
    pub fn assert_item_cas(
        &self,
        session_id: &str,
        branch: Option<&str>,
        expected_seq: i64,
        item_id: Id,
        kind: SessionItemKind,
        payload: Value,
        provenance: &str,
    ) -> RuntimeResult<i64> {
        let br = self.resolve_branch(session_id, branch)?;
        let (cur_seq, raw, _) = self.store.session_latest_snapshot(session_id, &br)?;
        if cur_seq != expected_seq {
            return Err(session_input_err(format!(
                "sequence mismatch on branch '{br}' in session '{session_id}': expected {expected_seq}, actual {cur_seq}"
            )));
        }
        let encoded = build_assert_payload(&br, &raw, &item_id, kind, payload, provenance)?;
        let seq = self.store.session_append_snapshot_cas(
            session_id,
            &br,
            expected_seq,
            &encoded,
            &format!("assert:{item_id}"),
        )?;
        Ok(seq)
    }

    /// Atomically forks `from_branch` into a new hypothesis branch `to_branch` (rejecting collisions).
    pub fn branch(
        &self,
        session_id: &str,
        from_branch: &str,
        to_branch: &str,
        switch_active: bool,
    ) -> RuntimeResult<i64> {
        Ok(self
            .store
            .session_fork_branch(session_id, from_branch, to_branch, switch_active)?)
    }

    /// Verifies all populated reasoning collections on `branch` deterministically.
    pub fn verify(
        &self,
        session_id: &str,
        branch: Option<&str>,
        active_conditions: BTreeSet<Id>,
        supersedes_lower_versions: bool,
    ) -> RuntimeResult<SessionVerifyReport> {
        self.verify_with_policy(
            session_id,
            branch,
            active_conditions,
            supersedes_lower_versions,
            true,
        )
    }

    /// Verifies all populated reasoning collections on `branch` with explicit
    /// deontic version and entrenchment supersession policies.
    pub fn verify_with_policy(
        &self,
        session_id: &str,
        branch: Option<&str>,
        active_conditions: BTreeSet<Id>,
        supersedes_lower_versions: bool,
        supersedes_lower_entrenchment: bool,
    ) -> RuntimeResult<SessionVerifyReport> {
        let branch = self.resolve_branch(session_id, branch)?;
        let (seq, raw, _) = self.store.session_latest_snapshot(session_id, &branch)?;
        let state: SessionState = decode_state(&raw)?;

        let mut obstruction_count = 0usize;
        let deontic = if state.norms.is_empty() {
            None
        } else {
            let ctx = DeonticContext {
                space_id: None,
                active_conditions,
                violated_norm_ids: BTreeSet::new(),
                supersedes_lower_versions,
                supersedes_lower_entrenchment,
            };
            let report = check_deontic_norms(&state.norms, &ctx)?;
            obstruction_count += report.obstructions.len();
            Some(report)
        };

        let (sat, sat_mus, sat_mcs) = verify_sat_section(&state, &mut obstruction_count)?;
        let difference = if state.diff_constraints.is_empty() {
            None
        } else {
            let system = DifferenceSystem {
                space_id: None,
                constraints: state.diff_constraints.clone(),
            };
            let report = solve_difference_constraints(&system)?;
            obstruction_count += report.obstructions.len();
            Some(report)
        };
        let status = if obstruction_count == 0 {
            "consistent"
        } else {
            "obstructed"
        }
        .to_owned();
        Ok(SessionVerifyReport {
            branch,
            seq,
            status,
            obstruction_count,
            deontic,
            sat,
            sat_mus,
            sat_mcs,
            difference,
        })
    }

    /// Ranks disambiguating observation actions using multi-claim VOI.
    pub fn ask_voi(
        &self,
        session_id: &str,
        branch: Option<&str>,
        cost_normalizer: f64,
    ) -> RuntimeResult<MultiClaimInformationGainReport> {
        let branch = self.resolve_branch(session_id, branch)?;
        let (_, raw, _) = self.store.session_latest_snapshot(session_id, &branch)?;
        let state: SessionState = decode_state(&raw)?;
        let opts = InformationGainOptions::new().with_cost_normalizer(cost_normalizer)?;
        Ok(score_multi_claim_information_gain(
            &state.claims,
            &state.voi_actions,
            &opts,
        )?)
    }

    /// Applies an AGM belief-revision operation and persists a new snapshot atomically.
    pub fn revise(
        &self,
        session_id: &str,
        branch: Option<&str>,
        operation: &RevisionOperation,
        supersedes_lower_versions: bool,
    ) -> RuntimeResult<(i64, RevisionReport)> {
        self.store
            .session_update_branch(session_id, branch, |_br, _cur_seq, raw| {
                let mut state: SessionState = decode_state(raw)?;
                let base = BeliefBase {
                    space_id: None,
                    items: state.beliefs.clone(),
                };
                let report = revise_belief_base(&base, operation, supersedes_lower_versions)?;
                state.beliefs = report.resulting_base.items.clone();
                for retracted in &report.retracted_ids {
                    state.item_reviews.remove(retracted);
                }
                for item in &state.beliefs {
                    state
                        .item_reviews
                        .entry(item.id.clone())
                        .or_insert(ReviewStatus::Unreviewed);
                }
                let encoded = encode_state(&state)?;
                Ok::<_, RuntimeError>((encoded, "agm_revise".to_owned(), report))
            })
    }

    /// Records an explicit human/workflow review decision on `item_id` and its audit row atomically.
    pub fn review_item(
        &self,
        session_id: &str,
        branch: Option<&str>,
        item_id: &Id,
        decision: CompletionReviewDecision,
        reviewer_id: &str,
        reason: &str,
    ) -> RuntimeResult<i64> {
        let (new_status, label) = match decision {
            CompletionReviewDecision::Accepted => (ReviewStatus::Accepted, "accepted"),
            CompletionReviewDecision::Rejected => (ReviewStatus::Rejected, "rejected"),
        };
        self.store.session_commit_review(
            session_id,
            branch,
            item_id.as_str(),
            label,
            reviewer_id,
            reason,
            |br, _cur_seq, raw| {
                let mut state: SessionState = decode_state(raw)?;
                if !state.item_reviews.contains_key(item_id) {
                    return Err(session_input_err(format!(
                        "unknown item '{item_id}' on branch '{br}'"
                    )));
                }
                state.item_reviews.insert(item_id.clone(), new_status);
                encode_state(&state)
            },
        )
    }

    /// Computes item and review-status differences between two branches.
    pub fn diff(
        &self,
        session_id: &str,
        from_branch: &str,
        to_branch: &str,
    ) -> RuntimeResult<SessionDiffReport> {
        let (_, raw_a, _) = self
            .store
            .session_latest_snapshot(session_id, from_branch)?;
        let (_, raw_b, _) = self.store.session_latest_snapshot(session_id, to_branch)?;
        let a: SessionState = decode_state(&raw_a)?;
        let b: SessionState = decode_state(&raw_b)?;
        let added_item_ids = b
            .item_reviews
            .keys()
            .filter(|k| !a.item_reviews.contains_key(*k))
            .cloned()
            .collect();
        let removed_item_ids = a
            .item_reviews
            .keys()
            .filter(|k| !b.item_reviews.contains_key(*k))
            .cloned()
            .collect();
        let review_status_changes = a
            .item_reviews
            .iter()
            .filter_map(|(k, va)| {
                b.item_reviews
                    .get(k)
                    .filter(|vb| *vb != va)
                    .map(|vb| format!("{k}: {va:?} -> {vb:?}"))
            })
            .collect();
        Ok(SessionDiffReport {
            from_branch: from_branch.to_owned(),
            to_branch: to_branch.to_owned(),
            added_item_ids,
            removed_item_ids,
            review_status_changes,
        })
    }

    /// Restores the state from historical `target_seq` by appending a new snapshot
    /// and a compensating `'rolled_back'` audit row atomically (append-only).
    pub fn rollback(
        &self,
        session_id: &str,
        branch: Option<&str>,
        target_seq: i64,
    ) -> RuntimeResult<i64> {
        Ok(self
            .store
            .session_rollback_to(session_id, branch, target_seq, "system")?)
    }

    /// Exports the latest snapshot, branch list, and review audit log for `branch`.
    pub fn export(
        &self,
        session_id: &str,
        branch: Option<&str>,
    ) -> RuntimeResult<SessionExportReport> {
        let branch = self.resolve_branch(session_id, branch)?;
        let (seq, raw, _) = self.store.session_latest_snapshot(session_id, &branch)?;
        let state: SessionState = decode_state(&raw)?;
        let branches = self.store.session_list_branches(session_id)?;
        let reviews = self.store.session_list_reviews(session_id, &branch)?;
        Ok(SessionExportReport {
            session_id: session_id.to_owned(),
            branch,
            seq,
            state,
            branches,
            reviews,
        })
    }

    /// Lists append-only accepted-resolution history entries for `space_id`.
    pub fn resolution_history(
        &self,
        space_id: &Id,
        resolution_key: Option<&str>,
    ) -> RuntimeResult<Vec<ResolutionHistoryEntry>> {
        Ok(self
            .store
            .list_resolution_history(space_id, resolution_key)?)
    }

    /// Lists append-only evidence history entries for `space_id`.
    pub fn evidence_history(
        &self,
        space_id: &Id,
        evidence_id: Option<&str>,
    ) -> RuntimeResult<Vec<EvidenceHistoryEntry>> {
        Ok(self.store.list_evidence_history(space_id, evidence_id)?)
    }

    fn resolve_branch(&self, session_id: &str, branch: Option<&str>) -> RuntimeResult<String> {
        match branch {
            Some(name) => Ok(name.to_owned()),
            None => Ok(self.store.session_active_branch(session_id)?),
        }
    }
}

fn verify_sat_section(
    state: &SessionState,
    obstruction_count: &mut usize,
) -> RuntimeResult<(Option<SatReport>, Option<MusReport>, Option<McsReport>)> {
    if state.clauses.is_empty() {
        return Ok((None, None, None));
    }
    let formula = CnfFormula {
        space_id: None,
        clauses: state.clauses.clone(),
    };
    let opts = SatOptions::default();
    let sat = solve_cnf(&formula, &opts)?;
    if matches!(sat.verdict, SatVerdict::Unsat) {
        let mus = extract_mus(&formula, &opts)?;
        let mcs = enumerate_mcs(&formula, &opts)?;
        if mus.is_some() {
            *obstruction_count += 1;
        }
        Ok((Some(sat), mus, Some(mcs)))
    } else {
        Ok((Some(sat), None, None))
    }
}

fn insert_typed_item(
    state: &mut SessionState,
    item_id: &Id,
    kind: SessionItemKind,
    payload: Value,
) -> RuntimeResult<()> {
    match kind {
        SessionItemKind::Belief => {
            let item: BeliefItem = parse_payload("belief", payload)?;
            if &item.id != item_id {
                return Err(session_input_err("belief.id must match item_id"));
            }
            state.beliefs.push(item);
        }
        SessionItemKind::Norm => {
            let mut item: DeonticNorm = parse_payload("norm", payload)?;
            if item.review_status == ReviewStatus::Accepted {
                return Err(session_input_err("asserted norms must start Unreviewed"));
            }
            item.review_status = ReviewStatus::Unreviewed;
            state.norms.push(item);
        }
        SessionItemKind::Clause => state.clauses.push(parse_payload("clause", payload)?),
        SessionItemKind::DiffConstraint => {
            state
                .diff_constraints
                .push(parse_payload("diff_constraint", payload)?);
        }
        SessionItemKind::UncertaintyClaim => {
            let mut item: UncertaintyState = parse_payload("claim", payload)?;
            item.review_status = ReviewStatus::Unreviewed;
            state.claims.push(item);
        }
        SessionItemKind::VoiAction => {
            let mut item: ObservationAction = parse_payload("voi_action", payload)?;
            item.review_status = ReviewStatus::Unreviewed;
            state.voi_actions.push(item);
        }
    }
    Ok(())
}

fn build_assert_payload(
    branch: &str,
    raw: &str,
    item_id: &Id,
    kind: SessionItemKind,
    payload: Value,
    provenance: &str,
) -> RuntimeResult<String> {
    let mut state: SessionState = decode_state(raw)?;
    if state.item_reviews.contains_key(item_id) {
        return Err(session_input_err(format!(
            "item '{item_id}' already exists on branch '{branch}'"
        )));
    }
    insert_typed_item(&mut state, item_id, kind, payload)?;
    state
        .item_reviews
        .insert(item_id.clone(), ReviewStatus::Unreviewed);
    state
        .provenance
        .insert(item_id.clone(), provenance.to_owned());
    encode_state(&state)
}

fn session_input_err(reason: impl Into<String>) -> RuntimeError {
    RuntimeError::workflow_construction("session", reason)
}

fn parse_payload<T: for<'de> Deserialize<'de>>(label: &str, value: Value) -> RuntimeResult<T> {
    serde_json::from_value(value)
        .map_err(|e| session_input_err(format!("invalid {label} payload: {e}")))
}

fn encode_state(state: &SessionState) -> RuntimeResult<String> {
    serde_json::to_string(state).map_err(|e| RuntimeError::serialization(e.to_string()))
}

fn decode_state(raw: &str) -> RuntimeResult<SessionState> {
    serde_json::from_str(raw)
        .map_err(|e| session_input_err(format!("corrupt session snapshot: {e}")))
}

#[cfg(test)]
#[path = "session_tests.rs"]
mod tests;
