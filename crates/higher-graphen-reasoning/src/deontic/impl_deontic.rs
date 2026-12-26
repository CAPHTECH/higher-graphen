//! Volatile BoDD Phase B implementation for conditional deontic logic checking.

use super::spec::{
    deontic_error, make_deontic_obstruction, DeonticChecker, DeonticContext, DeonticModality,
    DeonticNorm, DeonticReport, NormConflict, NormConflictKind,
};
use crate::obstruction::Obstruction;
use higher_graphen_core::{Id, Result};
use std::cmp::Reverse;
use std::collections::BTreeSet;

/// Default deterministic deontic (`O`/`P`/`F`) conflict checker.
#[derive(Clone, Copy, Debug, Default)]
pub struct DefaultDeonticChecker;

impl DeonticChecker for DefaultDeonticChecker {
    fn check(&self, norms: &[DeonticNorm], context: &DeonticContext) -> Result<DeonticReport> {
        ensure_unique_norm_ids(norms)?;
        let space_id = resolve_space_id(context)?;
        let ctd_triggered = collect_ctd_triggers(norms, &context.violated_norm_ids);
        let active = collect_active_norms(norms, &context.active_conditions, &ctd_triggered);
        let superseded_norm_ids =
            resolve_superseded(&active, &ctd_triggered, context.supersedes_lower_versions);
        let remaining = filter_remaining(&active, &superseded_norm_ids);
        let conflicts = collect_conflicts(&remaining, &ctd_triggered);
        let obstructions = build_obstructions(&space_id, &conflicts)?;
        let active_norm_ids = remaining.iter().map(|n| n.id.clone()).collect();

        Ok(DeonticReport {
            active_norm_ids,
            superseded_norm_ids,
            conflicts,
            obstructions,
        })
    }
}

fn ensure_unique_norm_ids(norms: &[DeonticNorm]) -> Result<()> {
    let mut seen = BTreeSet::new();
    for norm in norms {
        if !seen.insert(&norm.id) {
            return Err(deontic_error(
                "norms.id",
                format!("duplicate norm id `{}`", norm.id.as_str()),
            ));
        }
    }
    Ok(())
}

fn resolve_space_id(context: &DeonticContext) -> Result<Id> {
    match &context.space_id {
        Some(space_id) => Ok(space_id.clone()),
        None => Id::new("space/default"),
    }
}

fn collect_ctd_triggers<'a>(
    norms: &'a [DeonticNorm],
    violated_ids: &BTreeSet<Id>,
) -> BTreeSet<&'a Id> {
    let mut triggered = BTreeSet::new();
    for norm in norms {
        if violated_ids.contains(&norm.id) {
            triggered.extend(norm.contrary_to_duty_triggers.iter());
        }
    }
    triggered
}

fn collect_active_norms<'a>(
    norms: &'a [DeonticNorm],
    active_conditions: &BTreeSet<Id>,
    ctd_triggered: &BTreeSet<&Id>,
) -> Vec<&'a DeonticNorm> {
    let mut active: Vec<&DeonticNorm> = norms
        .iter()
        .filter(|norm| is_norm_active(norm, active_conditions, ctd_triggered))
        .collect();
    active.sort_by(|a, b| a.id.cmp(&b.id));
    active
}

fn is_norm_active(
    norm: &DeonticNorm,
    active_conditions: &BTreeSet<Id>,
    ctd_triggered: &BTreeSet<&Id>,
) -> bool {
    norm.conditions.is_subset(active_conditions) || ctd_triggered.contains(&norm.id)
}

fn norms_share_target(a: &DeonticNorm, b: &DeonticNorm) -> bool {
    a.scope == b.scope && a.target.action == b.target.action
}

/// Normalizes prohibitions via standard deontic duality `F(l) ≡ O(¬l)`.
fn normalize_modality(norm: &DeonticNorm) -> (bool, bool) {
    match norm.modality {
        DeonticModality::Obligation => (true, norm.target.negated),
        DeonticModality::Prohibition => (true, !norm.target.negated),
        DeonticModality::Permission => (false, norm.target.negated),
    }
}

fn base_conflict_kind(a: &DeonticNorm, b: &DeonticNorm) -> Option<NormConflictKind> {
    let (a_is_obl, a_neg) = normalize_modality(a);
    let (b_is_obl, b_neg) = normalize_modality(b);
    // P(a) and P(¬a) are always compatible (discretionary permission).
    if !a_is_obl && !b_is_obl {
        return None;
    }
    if a_neg == b_neg {
        return None;
    }
    if a_is_obl && b_is_obl {
        Some(NormConflictKind::ObligationProhibition)
    } else {
        Some(NormConflictKind::PermissionProhibition)
    }
}

fn classify_conflict(
    a: &DeonticNorm,
    b: &DeonticNorm,
    ctd_triggered: &BTreeSet<&Id>,
) -> Option<NormConflictKind> {
    if !norms_share_target(a, b) {
        return None;
    }
    let kind = base_conflict_kind(a, b)?;
    if ctd_triggered.contains(&a.id) || ctd_triggered.contains(&b.id) {
        Some(NormConflictKind::ContraryToDuty)
    } else {
        Some(kind)
    }
}

fn supersedes(winner: &DeonticNorm, loser: &DeonticNorm, supersedes_lower_versions: bool) -> bool {
    if winner.entrenchment > loser.entrenchment {
        return true;
    }
    winner.entrenchment == loser.entrenchment
        && supersedes_lower_versions
        && winner.effective_version > loser.effective_version
}

fn resolve_superseded(
    active: &[&DeonticNorm],
    ctd_triggered: &BTreeSet<&Id>,
    supersedes_lower_versions: bool,
) -> BTreeSet<Id> {
    let mut ranked = active.to_vec();
    ranked.sort_by_key(|n| (Reverse(n.entrenchment), Reverse(n.effective_version), &n.id));
    let mut superseded = BTreeSet::new();
    for winner in &ranked {
        if superseded.contains(&winner.id) {
            continue;
        }
        mark_losers(
            winner,
            &ranked,
            ctd_triggered,
            supersedes_lower_versions,
            &mut superseded,
        );
    }
    superseded
}

fn mark_losers(
    winner: &DeonticNorm,
    ranked: &[&DeonticNorm],
    ctd_triggered: &BTreeSet<&Id>,
    supersedes_lower_versions: bool,
    superseded: &mut BTreeSet<Id>,
) {
    for loser in ranked {
        let can_beat = !superseded.contains(&loser.id)
            && loser.id != winner.id
            && supersedes(winner, loser, supersedes_lower_versions);
        if can_beat && classify_conflict(winner, loser, ctd_triggered).is_some() {
            superseded.insert(loser.id.clone());
        }
    }
}

fn filter_remaining<'a>(
    active: &[&'a DeonticNorm],
    superseded: &BTreeSet<Id>,
) -> Vec<&'a DeonticNorm> {
    active
        .iter()
        .copied()
        .filter(|norm| !superseded.contains(&norm.id))
        .collect()
}

fn collect_conflicts(
    remaining: &[&DeonticNorm],
    ctd_triggered: &BTreeSet<&Id>,
) -> Vec<NormConflict> {
    let mut conflicts = Vec::new();
    for (idx, first) in remaining.iter().enumerate() {
        for second in &remaining[idx + 1..] {
            if let Some(kind) = classify_conflict(first, second, ctd_triggered) {
                conflicts.push(NormConflict {
                    kind,
                    first_norm_id: first.id.clone(),
                    second_norm_id: second.id.clone(),
                    scope: first.scope.clone(),
                    action: first.target.action.clone(),
                });
            }
        }
    }
    conflicts
}

fn build_obstructions(space_id: &Id, conflicts: &[NormConflict]) -> Result<Vec<Obstruction>> {
    let mut obstructions = Vec::with_capacity(conflicts.len());
    for (idx, conflict) in conflicts.iter().enumerate() {
        let oid = Id::new(format!("deontic_conflict_{idx}"))?;
        let summary = format!(
            "Deontic conflict {:?} between {} and {}",
            conflict.kind,
            conflict.first_norm_id.as_str(),
            conflict.second_norm_id.as_str()
        );
        let details = format!(
            "scope={}, action={}",
            conflict.scope.as_str(),
            conflict.action.as_str()
        );
        obstructions.push(make_deontic_obstruction(oid, space_id, summary, details)?);
    }
    Ok(obstructions)
}
