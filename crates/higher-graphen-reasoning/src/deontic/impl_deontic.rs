//! Volatile BoDD Phase B implementation for conditional deontic logic checking.

use super::spec::{
    deontic_error, make_deontic_obstruction, DeonticChecker, DeonticContext, DeonticModality,
    DeonticNorm, DeonticReport, NormConflict, NormConflictKind, NormSupersession,
    SupersessionReason,
};
use crate::obstruction::Obstruction;
use higher_graphen_core::{Id, Result};
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};

/// Default deterministic deontic (`O`/`P`/`F`) conflict checker.
#[derive(Clone, Copy, Debug, Default)]
pub struct DefaultDeonticChecker;

impl DeonticChecker for DefaultDeonticChecker {
    fn check(&self, norms: &[DeonticNorm], context: &DeonticContext) -> Result<DeonticReport> {
        ensure_unique_norm_ids(norms)?;
        let triggered_ctd = collect_triggered_ctd_norms(norms, context);
        let mut active = collect_active_norms(norms, context, &triggered_ctd);
        active.sort_by(|a, b| rank_key(a).cmp(&rank_key(b)));

        let superseded_reasons = resolve_supersessions(&active, context, &triggered_ctd);
        let superseded_norm_ids: BTreeSet<Id> = superseded_reasons.keys().cloned().collect();

        let mut surviving: Vec<&DeonticNorm> = active
            .into_iter()
            .filter(|norm| !superseded_norm_ids.contains(&norm.id))
            .collect();
        surviving.sort_by(|a, b| a.id.cmp(&b.id));

        let active_norm_ids: BTreeSet<Id> = surviving.iter().map(|norm| norm.id.clone()).collect();
        let conflicts = collect_conflicts(&surviving, &triggered_ctd);
        let obstructions = build_obstructions(&conflicts, context)?;

        Ok(DeonticReport {
            active_norm_ids,
            superseded_norm_ids,
            superseded_reasons,
            conflicts,
            obstructions,
        })
    }
}

fn rank_key(norm: &DeonticNorm) -> (Reverse<u32>, Reverse<u64>, &Id) {
    (
        Reverse(norm.entrenchment),
        Reverse(norm.effective_version),
        &norm.id,
    )
}

fn ensure_unique_norm_ids(norms: &[DeonticNorm]) -> Result<()> {
    let mut seen = BTreeSet::new();
    for norm in norms {
        if !seen.insert(&norm.id) {
            return Err(deontic_error(
                "norms",
                format!("duplicate norm id '{}'", norm.id),
            ));
        }
    }
    Ok(())
}

fn collect_triggered_ctd_norms(norms: &[DeonticNorm], context: &DeonticContext) -> BTreeSet<Id> {
    let mut triggered = BTreeSet::new();
    for norm in norms {
        let is_violated_obligation = norm.modality == DeonticModality::Obligation
            && context.violated_norm_ids.contains(&norm.id);
        if is_violated_obligation {
            for target_id in &norm.contrary_to_duty_triggers {
                triggered.insert(target_id.clone());
            }
        }
    }
    triggered
}

fn collect_active_norms<'a>(
    norms: &'a [DeonticNorm],
    context: &DeonticContext,
    triggered_ctd: &BTreeSet<Id>,
) -> Vec<&'a DeonticNorm> {
    norms
        .iter()
        .filter(|norm| {
            norm.conditions.is_subset(&context.active_conditions)
                || triggered_ctd.contains(&norm.id)
        })
        .collect()
}

fn canonical_polarity(norm: &DeonticNorm) -> (bool, bool) {
    match norm.modality {
        DeonticModality::Obligation => (true, norm.target.negated),
        DeonticModality::Prohibition => (true, !norm.target.negated),
        DeonticModality::Permission => (false, norm.target.negated),
    }
}

fn conflict_kind_for_pair(
    left: &DeonticNorm,
    right: &DeonticNorm,
    triggered_ctd: &BTreeSet<Id>,
) -> Option<NormConflictKind> {
    if left.scope != right.scope || left.target.action != right.target.action {
        return None;
    }
    let (left_is_obl, left_neg) = canonical_polarity(left);
    let (right_is_obl, right_neg) = canonical_polarity(right);
    if left_neg == right_neg {
        return None;
    }
    if !left_is_obl && !right_is_obl {
        return None;
    }
    classify_conflict_kind(left, right, left_is_obl, right_is_obl, triggered_ctd)
}

fn classify_conflict_kind(
    left: &DeonticNorm,
    right: &DeonticNorm,
    left_is_obl: bool,
    right_is_obl: bool,
    triggered_ctd: &BTreeSet<Id>,
) -> Option<NormConflictKind> {
    if triggered_ctd.contains(&left.id) || triggered_ctd.contains(&right.id) {
        Some(NormConflictKind::ContraryToDuty)
    } else if left_is_obl && right_is_obl {
        Some(NormConflictKind::ObligationProhibition)
    } else {
        Some(NormConflictKind::PermissionProhibition)
    }
}

fn supersession_reason(
    winner: &DeonticNorm,
    loser: &DeonticNorm,
    context: &DeonticContext,
) -> Option<SupersessionReason> {
    if context.supersedes_lower_entrenchment && winner.entrenchment > loser.entrenchment {
        return Some(SupersessionReason::HigherEntrenchment);
    }
    let same_entrenchment = winner.entrenchment == loser.entrenchment;
    let newer_version = winner.effective_version > loser.effective_version;
    if same_entrenchment && context.supersedes_lower_versions && newer_version {
        return Some(SupersessionReason::NewerVersion);
    }
    None
}

fn resolve_supersessions(
    ranked_active: &[&DeonticNorm],
    context: &DeonticContext,
    triggered_ctd: &BTreeSet<Id>,
) -> BTreeMap<Id, NormSupersession> {
    let mut superseded_reasons: BTreeMap<Id, NormSupersession> = BTreeMap::new();
    for (idx, winner) in ranked_active.iter().enumerate() {
        if superseded_reasons.contains_key(&winner.id) {
            continue;
        }
        for loser in &ranked_active[idx + 1..] {
            mark_if_superseded(winner, loser, context, triggered_ctd, &mut superseded_reasons);
        }
    }
    superseded_reasons
}

fn mark_if_superseded(
    winner: &DeonticNorm,
    loser: &DeonticNorm,
    context: &DeonticContext,
    triggered_ctd: &BTreeSet<Id>,
    superseded_reasons: &mut BTreeMap<Id, NormSupersession>,
) {
    if superseded_reasons.contains_key(&loser.id) {
        return;
    }
    if conflict_kind_for_pair(winner, loser, triggered_ctd).is_none() {
        return;
    }
    if let Some(reason) = supersession_reason(winner, loser, context) {
        superseded_reasons.insert(
            loser.id.clone(),
            NormSupersession {
                winner_norm_id: winner.id.clone(),
                reason,
            },
        );
    }
}

fn collect_conflicts(
    surviving: &[&DeonticNorm],
    triggered_ctd: &BTreeSet<Id>,
) -> Vec<NormConflict> {
    let mut conflicts = Vec::new();
    for (idx, left) in surviving.iter().enumerate() {
        for right in &surviving[idx + 1..] {
            if let Some(kind) = conflict_kind_for_pair(left, right, triggered_ctd) {
                conflicts.push(NormConflict {
                    kind,
                    first_norm_id: left.id.clone(),
                    second_norm_id: right.id.clone(),
                    scope: left.scope.clone(),
                    action: left.target.action.clone(),
                });
            }
        }
    }
    conflicts
}

fn build_obstructions(
    conflicts: &[NormConflict],
    context: &DeonticContext,
) -> Result<Vec<Obstruction>> {
    let space_id = match &context.space_id {
        Some(id) => id.clone(),
        None => Id::new("space/default")?,
    };
    let mut obstructions = Vec::with_capacity(conflicts.len());
    for (idx, conflict) in conflicts.iter().enumerate() {
        let obs_id = Id::new(format!("obstruction/deontic/{}", idx + 1))?;
        let summary = format!(
            "Deontic conflict on scope '{}' action '{}'",
            conflict.scope, conflict.action
        );
        let details = format!(
            "{:?} between norms '{}' and '{}'",
            conflict.kind, conflict.first_norm_id, conflict.second_norm_id
        );
        obstructions.push(make_deontic_obstruction(
            obs_id,
            &space_id,
            summary,
            details,
        )?);
    }
    Ok(obstructions)
}
