//! Volatile BoDD Phase B implementation for entrenchment-ordered AGM belief revision.

use super::spec::{
    deontic_error, make_deontic_obstruction, BeliefBase, BeliefItem, BeliefReviser,
    RevisionOperation, RevisionReport,
};
use crate::obstruction::Obstruction;
use higher_graphen_core::{Id, Result};
use std::collections::{BTreeMap, BTreeSet};

/// Default deterministic AGM-inspired belief reviser.
#[derive(Clone, Copy, Debug, Default)]
pub struct DefaultBeliefReviser;

impl BeliefReviser for DefaultBeliefReviser {
    fn apply(
        &self,
        base: &BeliefBase,
        operation: &RevisionOperation,
        supersedes_lower_versions: bool,
    ) -> Result<RevisionReport> {
        let existing_ids = ensure_unique_item_ids(&base.items)?;
        let space_id = resolve_space_id(base)?;
        match operation {
            RevisionOperation::Expand(item) => apply_expand(base, item, &existing_ids, &space_id),
            RevisionOperation::Contract {
                proposition,
                negated,
            } => apply_contract(base, proposition, *negated, &space_id),
            RevisionOperation::Revise(item) => apply_revise(
                base,
                item,
                &existing_ids,
                &space_id,
                supersedes_lower_versions,
            ),
        }
    }
}

fn ensure_unique_item_ids(items: &[BeliefItem]) -> Result<BTreeSet<Id>> {
    let mut seen = BTreeSet::new();
    for item in items {
        if !seen.insert(item.id.clone()) {
            return Err(deontic_error(
                "base.items.id",
                format!("duplicate belief item id `{}`", item.id.as_str()),
            ));
        }
    }
    Ok(seen)
}

fn ensure_new_item_id(existing_ids: &BTreeSet<Id>, new_id: &Id) -> Result<()> {
    if existing_ids.contains(new_id) {
        return Err(deontic_error(
            "operation.item.id",
            format!("duplicate belief item id `{}`", new_id.as_str()),
        ));
    }
    Ok(())
}

fn resolve_space_id(base: &BeliefBase) -> Result<Id> {
    match &base.space_id {
        Some(space_id) => Ok(space_id.clone()),
        None => Id::new("space/default"),
    }
}

fn build_polarity_index(items: &[BeliefItem]) -> BTreeMap<Id, BTreeSet<bool>> {
    let mut index: BTreeMap<Id, BTreeSet<bool>> = BTreeMap::new();
    for item in items {
        index
            .entry(item.proposition.clone())
            .or_default()
            .insert(item.negated);
    }
    index
}

fn polarity_obstructions(
    space_id: &Id,
    polarity_index: &BTreeMap<Id, BTreeSet<bool>>,
) -> Result<Vec<Obstruction>> {
    let mut obstructions = Vec::new();
    for (prop, polarities) in polarity_index {
        if polarities.len() > 1 {
            let oid = Id::new(format!("belief_conflict_{}", obstructions.len()))?;
            let summary = format!(
                "Conflicting polarities held for proposition {}",
                prop.as_str()
            );
            let details = format!("proposition={} has both true and false", prop.as_str());
            obstructions.push(make_deontic_obstruction(oid, space_id, summary, details)?);
        }
    }
    Ok(obstructions)
}

fn apply_expand(
    base: &BeliefBase,
    item: &BeliefItem,
    existing_ids: &BTreeSet<Id>,
    space_id: &Id,
) -> Result<RevisionReport> {
    ensure_new_item_id(existing_ids, &item.id)?;
    let mut items = base.items.clone();
    items.push(item.clone());
    let polarity_index = build_polarity_index(&items);
    let unresolved_obstructions = polarity_obstructions(space_id, &polarity_index)?;
    Ok(RevisionReport {
        resulting_base: BeliefBase {
            space_id: base.space_id.clone(),
            items,
        },
        retracted_ids: BTreeSet::new(),
        superseded_ids: BTreeSet::new(),
        unresolved_obstructions,
        polarity_index,
    })
}

fn apply_contract(
    base: &BeliefBase,
    proposition: &Id,
    negated: bool,
    space_id: &Id,
) -> Result<RevisionReport> {
    let mut items = Vec::with_capacity(base.items.len());
    let mut retracted_ids = BTreeSet::new();
    for item in &base.items {
        if &item.proposition == proposition && item.negated == negated {
            retracted_ids.insert(item.id.clone());
        } else {
            items.push(item.clone());
        }
    }
    let polarity_index = build_polarity_index(&items);
    let unresolved_obstructions = polarity_obstructions(space_id, &polarity_index)?;
    Ok(RevisionReport {
        resulting_base: BeliefBase {
            space_id: base.space_id.clone(),
            items,
        },
        retracted_ids,
        superseded_ids: BTreeSet::new(),
        unresolved_obstructions,
        polarity_index,
    })
}

fn conflicts_with(existing: &BeliefItem, incoming: &BeliefItem) -> bool {
    existing.proposition == incoming.proposition && existing.negated != incoming.negated
}

fn should_supersede(
    incoming: &BeliefItem,
    existing: &BeliefItem,
    supersedes_lower_versions: bool,
) -> bool {
    if incoming.entrenchment > existing.entrenchment {
        return true;
    }
    incoming.entrenchment == existing.entrenchment
        && supersedes_lower_versions
        && incoming.version > existing.version
}

fn apply_revise(
    base: &BeliefBase,
    item: &BeliefItem,
    existing_ids: &BTreeSet<Id>,
    space_id: &Id,
    supersedes_lower_versions: bool,
) -> Result<RevisionReport> {
    ensure_new_item_id(existing_ids, &item.id)?;
    let has_conflict = base.items.iter().any(|old| conflicts_with(old, item));
    if !has_conflict {
        return apply_expand(base, item, existing_ids, space_id);
    }
    let dominated = base
        .items
        .iter()
        .any(|old| conflicts_with(old, item) && old.entrenchment > item.entrenchment);
    if dominated {
        return apply_dominated_revision(base, item, space_id, supersedes_lower_versions);
    }
    apply_active_revision(base, item, space_id, supersedes_lower_versions)
}

fn best_rank(base: &BeliefBase, proposition: &Id, negated: bool) -> (u32, u64) {
    base.items
        .iter()
        .filter(|old| &old.proposition == proposition && old.negated == negated)
        .map(|old| (old.entrenchment, old.version))
        .max()
        .unwrap_or((0, 0))
}

fn partition_dominated_conflict(
    base: &BeliefBase,
    item: &BeliefItem,
    supersedes_lower_versions: bool,
) -> (Vec<BeliefItem>, BTreeSet<Id>, BTreeSet<Id>) {
    let best_opp = best_rank(base, &item.proposition, !item.negated);
    let best_same = best_rank(base, &item.proposition, item.negated);
    let keep_same = best_same.0 > best_opp.0
        || (supersedes_lower_versions && best_same.0 == best_opp.0 && best_same.1 > best_opp.1);
    let winner = if keep_same { best_same } else { best_opp };
    let mut items = Vec::with_capacity(base.items.len());
    let mut retracted_ids = BTreeSet::new();
    let mut superseded_ids = BTreeSet::new();
    for old in &base.items {
        let same_prop = old.proposition == item.proposition;
        let is_loser = same_prop && (old.negated == item.negated) != keep_same;
        if is_loser {
            retracted_ids.insert(old.id.clone());
            let is_superseded = old.entrenchment < winner.0
                || (supersedes_lower_versions
                    && old.entrenchment == winner.0
                    && old.version < winner.1);
            if is_superseded {
                superseded_ids.insert(old.id.clone());
            }
        } else {
            items.push(old.clone());
        }
    }
    (items, retracted_ids, superseded_ids)
}

fn apply_dominated_revision(
    base: &BeliefBase,
    item: &BeliefItem,
    space_id: &Id,
    supersedes_lower_versions: bool,
) -> Result<RevisionReport> {
    let (items, retracted_ids, superseded_ids) =
        partition_dominated_conflict(base, item, supersedes_lower_versions);
    let polarity_index = build_polarity_index(&items);
    let mut unresolved_obstructions = polarity_obstructions(space_id, &polarity_index)?;
    let oid = Id::new(format!(
        "belief_suppressed_{}",
        unresolved_obstructions.len()
    ))?;
    let summary = format!(
        "Incoming belief {} suppressed by higher entrenchment",
        item.id.as_str()
    );
    let details = format!(
        "proposition={}, incoming_entrenchment={}",
        item.proposition.as_str(),
        item.entrenchment
    );
    unresolved_obstructions.push(make_deontic_obstruction(oid, space_id, summary, details)?);
    Ok(RevisionReport {
        resulting_base: BeliefBase {
            space_id: base.space_id.clone(),
            items,
        },
        retracted_ids,
        superseded_ids,
        unresolved_obstructions,
        polarity_index,
    })
}

fn apply_active_revision(
    base: &BeliefBase,
    item: &BeliefItem,
    space_id: &Id,
    supersedes_lower_versions: bool,
) -> Result<RevisionReport> {
    let mut items = Vec::with_capacity(base.items.len() + 1);
    let mut retracted_ids = BTreeSet::new();
    let mut superseded_ids = BTreeSet::new();
    let mut equal_retracted = Vec::new();
    for old in &base.items {
        if conflicts_with(old, item) {
            retracted_ids.insert(old.id.clone());
            if should_supersede(item, old, supersedes_lower_versions) {
                superseded_ids.insert(old.id.clone());
            } else {
                equal_retracted.push(old.id.clone());
            }
        } else {
            items.push(old.clone());
        }
    }
    items.push(item.clone());
    let polarity_index = build_polarity_index(&items);
    let mut unresolved_obstructions = polarity_obstructions(space_id, &polarity_index)?;
    for old_id in equal_retracted {
        let oid = Id::new(format!(
            "belief_equal_retract_{}",
            unresolved_obstructions.len()
        ))?;
        let summary = format!(
            "Incoming belief {} retracted equal-priority opposite {} without supersession",
            item.id.as_str(),
            old_id.as_str()
        );
        let details = format!("proposition={}", item.proposition.as_str());
        unresolved_obstructions.push(make_deontic_obstruction(oid, space_id, summary, details)?);
    }
    Ok(RevisionReport {
        resulting_base: BeliefBase {
            space_id: base.space_id.clone(),
            items,
        },
        retracted_ids,
        superseded_ids,
        unresolved_obstructions,
        polarity_index,
    })
}
