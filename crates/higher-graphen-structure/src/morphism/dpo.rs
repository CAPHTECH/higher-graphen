//! Double-Pushout (DPO) graph rewriting checks and critical-pair conflict analysis.

use super::{Cell, Incidence};
use crate::space::{SpacePatch, SpacePatchOp, SpaceReader, TraversalDirection};
use higher_graphen_core::{Id, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Structured Double-Pushout rewrite rule `L ← K → R` encoded over a single space.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DpoRule {
    /// Rule identifier.
    pub id: Id,
    /// Target space identifier.
    pub space_id: Id,
    /// Cells deleted by the rule (`L \ K`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub delete_cell_ids: Vec<Id>,
    /// Cells preserved by the rule (`K`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub preserve_cell_ids: Vec<Id>,
    /// Cells added by the rule (`R \ K`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub add_cells: Vec<Cell>,
    /// Incidences deleted by the rule (`L \ K`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub delete_incidence_ids: Vec<Id>,
    /// Incidences preserved by the rule (`K`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub preserve_incidence_ids: Vec<Id>,
    /// Incidences added by the rule (`R \ K`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub add_incidences: Vec<Incidence>,
}

/// Reason a DPO rewrite rule cannot be applied safely.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DpoObstructionKind {
    /// Deleting a cell would leave an external incidence dangling.
    DanglingIncidence,
    /// A required LHS cell or incidence is absent from the host graph.
    MissingLhsElement,
    /// An element appears in both delete and preserve sets.
    IdentificationConflict,
    /// An element to add already exists in the host graph.
    DuplicateAddElement,
}

/// Structured obstruction preventing DPO application.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DpoObstruction {
    /// Obstruction category.
    pub kind: DpoObstructionKind,
    /// Primary cell or incidence causing the obstruction.
    pub element_id: Id,
    /// Related cell/incidence identifier when applicable.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub related_id: Option<Id>,
    /// Human-readable explanation.
    pub reason: String,
}

/// Result of checking DPO applicability and gluing conditions.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DpoApplicationReport {
    /// Evaluated rule identifier.
    pub rule_id: Id,
    /// True when the rule satisfies LHS, identification, and dangling conditions.
    pub applicable: bool,
    /// Equivalent atomic [`SpacePatch`] emitted when `applicable` is true.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub patch: Option<SpacePatch>,
    /// Obstructions preventing safe DPO application.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub obstructions: Vec<DpoObstruction>,
}

/// Category of critical-pair conflict between two concurrent DPO rules.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CriticalPairConflictKind {
    /// One rule deletes a cell preserved by the other.
    DeleteUseCell,
    /// One rule deletes an incidence preserved by the other.
    DeleteUseIncidence,
    /// Both rules attempt to delete the same element.
    DeleteDeleteCollision,
    /// Both rules attempt to add the same element identifier.
    AddAddCollision,
    /// One rule deletes a cell that the other rule attaches a new incidence to.
    DanglingCreation,
}

/// Single critical-pair conflict witness between two DPO rules.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CriticalPairConflict {
    /// Conflict category.
    pub kind: CriticalPairConflictKind,
    /// Conflicting cell or incidence identifier.
    pub element_id: Id,
    /// Deterministic explanation.
    pub reason: String,
}

/// Result of DPO parallel-independence checking between two rules.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ParallelIndependenceReport {
    /// First rule identifier.
    pub rule_a_id: Id,
    /// Second rule identifier.
    pub rule_b_id: Id,
    /// True when applying A then B and B then A yield the same result without conflicts.
    pub parallel_independent: bool,
    /// Detected critical-pair conflicts.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub conflicts: Vec<CriticalPairConflict>,
}

fn check_identification_and_presence<R: SpaceReader>(
    reader: &R,
    rule: &DpoRule,
    obstructions: &mut Vec<DpoObstruction>,
) -> Result<()> {
    let del_cells: BTreeSet<&Id> = rule.delete_cell_ids.iter().collect();
    let pres_cells: BTreeSet<&Id> = rule.preserve_cell_ids.iter().collect();
    for cid in del_cells.intersection(&pres_cells) {
        obstructions.push(DpoObstruction {
            kind: DpoObstructionKind::IdentificationConflict,
            element_id: (*cid).clone(),
            related_id: None,
            reason: "cell appears in both delete and preserve sets".to_owned(),
        });
    }
    for cid in del_cells.union(&pres_cells) {
        if reader.get_cell(cid)?.is_none() {
            obstructions.push(DpoObstruction {
                kind: DpoObstructionKind::MissingLhsElement,
                element_id: (*cid).clone(),
                related_id: None,
                reason: "LHS cell missing in space".to_owned(),
            });
        }
    }
    Ok(())
}

fn check_dangling_condition<R: SpaceReader>(
    reader: &R,
    rule: &DpoRule,
    obstructions: &mut Vec<DpoObstruction>,
) -> Result<()> {
    let del_inc: BTreeSet<&Id> = rule.delete_incidence_ids.iter().collect();
    for cid in &rule.delete_cell_ids {
        let edges = reader.incident_edges(&rule.space_id, cid, TraversalDirection::Both, &[])?;
        for edge in edges {
            if !del_inc.contains(&edge.id) {
                obstructions.push(DpoObstruction {
                    kind: DpoObstructionKind::DanglingIncidence,
                    element_id: edge.id,
                    related_id: Some(cid.clone()),
                    reason: format!("deleting cell {cid} leaves incidence dangling"),
                });
            }
        }
    }
    Ok(())
}

/// Validates a DPO rule against `reader` (LHS presence, identification, and gluing condition).
pub fn evaluate_dpo_rule_in<R: SpaceReader>(
    reader: &R,
    rule: &DpoRule,
) -> Result<DpoApplicationReport> {
    let mut obstructions = Vec::new();
    check_identification_and_presence(reader, rule, &mut obstructions)?;
    check_dangling_condition(reader, rule, &mut obstructions)?;
    for cell in &rule.add_cells {
        if reader.get_cell(&cell.id)?.is_some() {
            obstructions.push(DpoObstruction {
                kind: DpoObstructionKind::DuplicateAddElement,
                element_id: cell.id.clone(),
                related_id: None,
                reason: "cell to add already exists".to_owned(),
            });
        }
    }
    for inc in &rule.add_incidences {
        if reader.get_incidence(&inc.id)?.is_some() {
            obstructions.push(DpoObstruction {
                kind: DpoObstructionKind::DuplicateAddElement,
                element_id: inc.id.clone(),
                related_id: None,
                reason: "incidence to add already exists".to_owned(),
            });
        }
    }
    let applicable = obstructions.is_empty();
    let patch = if applicable {
        let mut p = SpacePatch::new(rule.space_id.clone());
        for iid in &rule.delete_incidence_ids {
            p = p.remove_incidence(iid.clone());
        }
        for cid in &rule.delete_cell_ids {
            p = p.remove_cell(cid.clone());
        }
        for cell in &rule.add_cells {
            p = p.upsert_cell(cell.clone());
        }
        for inc in &rule.add_incidences {
            p = p.upsert_incidence(inc.clone());
        }
        Some(p)
    } else {
        None
    };
    Ok(DpoApplicationReport {
        rule_id: rule.id.clone(),
        applicable,
        patch,
        obstructions,
    })
}

fn check_directed_conflicts(
    del_a_cells: &BTreeSet<&Id>,
    del_a_incs: &BTreeSet<&Id>,
    rule_b: &DpoRule,
    conflicts: &mut Vec<CriticalPairConflict>,
) {
    for c in &rule_b.preserve_cell_ids {
        if del_a_cells.contains(c) {
            conflicts.push(CriticalPairConflict {
                kind: CriticalPairConflictKind::DeleteUseCell,
                element_id: c.clone(),
                reason: format!("deleted cell {c} is preserved by {}", rule_b.id),
            });
        }
    }
    for i in &rule_b.preserve_incidence_ids {
        if del_a_incs.contains(i) {
            conflicts.push(CriticalPairConflict {
                kind: CriticalPairConflictKind::DeleteUseIncidence,
                element_id: i.clone(),
                reason: format!("deleted incidence {i} is preserved by {}", rule_b.id),
            });
        }
    }
    for inc in &rule_b.add_incidences {
        if del_a_cells.contains(&inc.from_cell_id) || del_a_cells.contains(&inc.to_cell_id) {
            conflicts.push(CriticalPairConflict {
                kind: CriticalPairConflictKind::DanglingCreation,
                element_id: inc.id.clone(),
                reason: format!(
                    "{} attaches new incidence {} to a deleted cell",
                    rule_b.id, inc.id
                ),
            });
        }
    }
}

/// Checks whether two concurrent DPO rewrite rules are parallel independent (conflict-free).
#[must_use]
pub fn check_parallel_independence(
    rule_a: &DpoRule,
    rule_b: &DpoRule,
) -> ParallelIndependenceReport {
    let del_a_cells: BTreeSet<&Id> = rule_a.delete_cell_ids.iter().collect();
    let del_b_cells: BTreeSet<&Id> = rule_b.delete_cell_ids.iter().collect();
    let del_a_incs: BTreeSet<&Id> = rule_a.delete_incidence_ids.iter().collect();
    let del_b_incs: BTreeSet<&Id> = rule_b.delete_incidence_ids.iter().collect();
    let mut conflicts = Vec::new();
    for cid in del_a_cells.intersection(&del_b_cells) {
        conflicts.push(CriticalPairConflict {
            kind: CriticalPairConflictKind::DeleteDeleteCollision,
            element_id: (*cid).clone(),
            reason: "both rules delete the same cell".to_owned(),
        });
    }
    for iid in del_a_incs.intersection(&del_b_incs) {
        conflicts.push(CriticalPairConflict {
            kind: CriticalPairConflictKind::DeleteDeleteCollision,
            element_id: (*iid).clone(),
            reason: "both rules delete the same incidence".to_owned(),
        });
    }
    let add_a_cells: BTreeSet<&Id> = rule_a.add_cells.iter().map(|c| &c.id).collect();
    for c in &rule_b.add_cells {
        if add_a_cells.contains(&c.id) {
            conflicts.push(CriticalPairConflict {
                kind: CriticalPairConflictKind::AddAddCollision,
                element_id: c.id.clone(),
                reason: "both rules add the same cell identifier".to_owned(),
            });
        }
    }
    check_directed_conflicts(&del_a_cells, &del_a_incs, rule_b, &mut conflicts);
    check_directed_conflicts(&del_b_cells, &del_b_incs, rule_a, &mut conflicts);
    ParallelIndependenceReport {
        rule_a_id: rule_a.id.clone(),
        rule_b_id: rule_b.id.clone(),
        parallel_independent: conflicts.is_empty(),
        conflicts,
    }
}

/// Derives a DPO rule view from an atomic [`SpacePatch`].
#[must_use]
pub fn dpo_rule_from_patch(rule_id: Id, patch: &SpacePatch) -> DpoRule {
    let mut rule = DpoRule {
        id: rule_id,
        space_id: patch.space_id.clone(),
        delete_cell_ids: Vec::new(),
        preserve_cell_ids: Vec::new(),
        add_cells: Vec::new(),
        delete_incidence_ids: Vec::new(),
        preserve_incidence_ids: Vec::new(),
        add_incidences: Vec::new(),
    };
    for op in &patch.operations {
        match op {
            SpacePatchOp::RemoveCell { cell_id } => rule.delete_cell_ids.push(cell_id.clone()),
            SpacePatchOp::UpsertCell { cell } => rule.add_cells.push(cell.clone()),
            SpacePatchOp::RemoveIncidence { incidence_id } => {
                rule.delete_incidence_ids.push(incidence_id.clone());
            }
            SpacePatchOp::UpsertIncidence { incidence } => {
                rule.add_incidences.push(incidence.clone())
            }
            SpacePatchOp::UpsertComplex { .. } | SpacePatchOp::RemoveComplex { .. } => {}
        }
    }
    rule
}
