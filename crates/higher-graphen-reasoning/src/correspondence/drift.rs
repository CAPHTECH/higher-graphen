//! Generic functorial commutativity drift detector over [`Morphism`] cell mappings.

use crate::obstruction::{
    Obstruction, ObstructionExplanation, ObstructionType, RequiredResolution,
};
use higher_graphen_core::{Id, Provenance, Result, ReviewStatus, Severity};
use higher_graphen_structure::morphism::Morphism;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Classification of one change observed relative to a [`Morphism`].
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DriftDirection {
    /// Source cell changed while its mapped target cell remained unchanged.
    SourceOnly,
    /// Target cell changed while its mapped source cell remained unchanged.
    TargetOnly,
    /// Both mapped endpoints changed together.
    BothChanged,
    /// Source cell changed without a mapping or declared `lost_structure` entry.
    UnmappedSource,
    /// Target cell changed without any incoming source mapping.
    UnmappedTarget,
}

/// One structured drift finding produced by [`detect_functorial_drift`].
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct FunctorialDriftFinding {
    /// Morphism checked for commutativity.
    pub morphism_id: Id,
    /// Asymmetric or symmetric change classification.
    pub direction: DriftDirection,
    /// Source cell involved, when applicable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_cell_id: Option<Id>,
    /// Target cell involved, when applicable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_cell_id: Option<Id>,
    /// Severity classification.
    pub severity: Severity,
    /// Concise human-readable explanation.
    pub explanation: String,
}

/// Result of checking whether source and target cell changes commute under a [`Morphism`].
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct FunctorialDriftReport {
    /// Morphism identifier checked.
    pub morphism_id: Id,
    /// True when no asymmetric drift obstructions were emitted.
    pub commutative: bool,
    /// All classified findings in deterministic order.
    pub findings: Vec<FunctorialDriftFinding>,
    /// Asymmetric drift obstructions (strictly `ReviewStatus::Unreviewed`).
    pub obstructions: Vec<Obstruction>,
}

/// Detects non-commutative (asymmetric) changes across a [`Morphism`]'s `cell_mapping`.
///
/// Emitted obstructions always carry [`ReviewStatus::Unreviewed`] regardless of the
/// review status on the caller-supplied `provenance`.
pub fn detect_functorial_drift(
    morphism: &Morphism,
    changed_source_cells: &BTreeSet<Id>,
    changed_target_cells: &BTreeSet<Id>,
    provenance: &Provenance,
) -> Result<FunctorialDriftReport> {
    let unreviewed_prov = provenance
        .clone()
        .with_review_status(ReviewStatus::Unreviewed);
    let mut findings = Vec::new();
    let mut obstructions = Vec::new();
    let mut mapped_targets: BTreeSet<&Id> = BTreeSet::new();

    for (src, tgt) in &morphism.cell_mapping {
        mapped_targets.insert(tgt);
        check_mapped_pair(
            morphism,
            src,
            tgt,
            changed_source_cells.contains(src),
            changed_target_cells.contains(tgt),
            &unreviewed_prov,
            &mut findings,
            &mut obstructions,
        )?;
    }
    collect_unmapped_findings(
        morphism,
        changed_source_cells,
        changed_target_cells,
        &mapped_targets,
        &mut findings,
    );
    let commutative = obstructions.is_empty();
    Ok(FunctorialDriftReport {
        morphism_id: morphism.id.clone(),
        commutative,
        findings,
        obstructions,
    })
}

#[allow(clippy::too_many_arguments)]
fn check_mapped_pair(
    morphism: &Morphism,
    src: &Id,
    tgt: &Id,
    src_changed: bool,
    tgt_changed: bool,
    prov: &Provenance,
    findings: &mut Vec<FunctorialDriftFinding>,
    obstructions: &mut Vec<Obstruction>,
) -> Result<()> {
    match (src_changed, tgt_changed) {
        (true, false) => {
            let msg = format!(
                "Morphism `{}`: source `{src}` changed without mapped target `{tgt}`",
                morphism.id
            );
            findings.push(FunctorialDriftFinding {
                morphism_id: morphism.id.clone(),
                direction: DriftDirection::SourceOnly,
                source_cell_id: Some(src.clone()),
                target_cell_id: Some(tgt.clone()),
                severity: Severity::High,
                explanation: msg.clone(),
            });
            obstructions.push(build_drift_obstruction(
                &morphism.id,
                &morphism.target_space_id,
                "source_only",
                src,
                tgt,
                msg,
                prov,
            )?);
        }
        (false, true) => {
            let msg = format!(
                "Morphism `{}`: target `{tgt}` changed without mapped source `{src}`",
                morphism.id
            );
            findings.push(FunctorialDriftFinding {
                morphism_id: morphism.id.clone(),
                direction: DriftDirection::TargetOnly,
                source_cell_id: Some(src.clone()),
                target_cell_id: Some(tgt.clone()),
                severity: Severity::High,
                explanation: msg.clone(),
            });
            obstructions.push(build_drift_obstruction(
                &morphism.id,
                &morphism.source_space_id,
                "target_only",
                src,
                tgt,
                msg,
                prov,
            )?);
        }
        (true, true) => {
            findings.push(FunctorialDriftFinding {
                morphism_id: morphism.id.clone(),
                direction: DriftDirection::BothChanged,
                source_cell_id: Some(src.clone()),
                target_cell_id: Some(tgt.clone()),
                severity: Severity::Low,
                explanation: format!(
                    "Morphism `{}`: `{src}` and `{tgt}` updated together",
                    morphism.id
                ),
            });
        }
        (false, false) => {}
    }
    Ok(())
}

fn collect_unmapped_findings(
    morphism: &Morphism,
    changed_source_cells: &BTreeSet<Id>,
    changed_target_cells: &BTreeSet<Id>,
    mapped_targets: &BTreeSet<&Id>,
    findings: &mut Vec<FunctorialDriftFinding>,
) {
    let lost_ids: BTreeSet<&Id> = morphism
        .lost_structure
        .iter()
        .map(|l| &l.source_element_id)
        .collect();
    for src in changed_source_cells {
        if !morphism.cell_mapping.contains_key(src) && !lost_ids.contains(src) {
            findings.push(FunctorialDriftFinding {
                morphism_id: morphism.id.clone(),
                direction: DriftDirection::UnmappedSource,
                source_cell_id: Some(src.clone()),
                target_cell_id: None,
                severity: Severity::Low,
                explanation: format!(
                    "Morphism `{}`: changed source `{src}` has no target mapping",
                    morphism.id
                ),
            });
        }
    }
    for tgt in changed_target_cells {
        if !mapped_targets.contains(tgt) {
            findings.push(FunctorialDriftFinding {
                morphism_id: morphism.id.clone(),
                direction: DriftDirection::UnmappedTarget,
                source_cell_id: None,
                target_cell_id: Some(tgt.clone()),
                severity: Severity::Low,
                explanation: format!(
                    "Morphism `{}`: changed target `{tgt}` has no source mapping",
                    morphism.id
                ),
            });
        }
    }
}

fn build_drift_obstruction(
    morphism_id: &Id,
    space_id: &Id,
    kind: &str,
    src: &Id,
    tgt: &Id,
    summary: String,
    prov: &Provenance,
) -> Result<Obstruction> {
    let obs_id = Id::new(format!("obs:drift:{morphism_id}:{kind}:{src}->{tgt}"))?;
    Ok(Obstruction::new(
        obs_id,
        space_id.clone(),
        ObstructionType::custom("functorial_asymmetric_drift")?,
        ObstructionExplanation::new(summary)?,
        Severity::High,
        prov.clone(),
    )
    .with_location_cell(src.clone())
    .with_location_cell(tgt.clone())
    .with_required_resolution(RequiredResolution::new(
        "Update the counterpart element or revise the morphism mapping, then re-verify.",
    )?))
}

#[cfg(test)]
#[path = "drift_tests.rs"]
mod tests;
