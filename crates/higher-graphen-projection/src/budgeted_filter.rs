//! Filtering helpers for budgeted hierarchical projections.

use super::BudgetedProjectionInput;
use crate::normalized_text;
use higher_graphen_core::{Id, Result};
use higher_graphen_structure::space::{Cell, SpaceReader};
use std::collections::{BTreeMap, BTreeSet};

pub(super) const BATCH_CHUNK_SIZE: usize = 256;

pub(super) fn validate_filter_fields(
    allowed_cell_types: Vec<String>,
    excluded_cell_types: Vec<String>,
    allowed_context_ids: Vec<Id>,
) -> Result<(Vec<String>, Vec<String>, Vec<Id>)> {
    let allowed = normalize_unique_texts(allowed_cell_types, "allowed_cell_types")?;
    let excluded = normalize_unique_texts(excluded_cell_types, "excluded_cell_types")?;
    let contexts = allowed_context_ids
        .into_iter()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    Ok((allowed, excluded, contexts))
}

fn normalize_unique_texts(values: Vec<String>, field: &'static str) -> Result<Vec<String>> {
    let normalized = values
        .into_iter()
        .map(|value| normalized_text(value, field))
        .collect::<Result<BTreeSet<_>>>()?;
    Ok(normalized.into_iter().collect())
}

pub(super) fn matches_projection_filters(cell: &Cell, input: &BudgetedProjectionInput) -> bool {
    if !matches_dimension(cell, input) {
        return false;
    }
    if !matches_cell_types(cell, input) {
        return false;
    }
    matches_contexts(cell, input)
}

fn matches_dimension(cell: &Cell, input: &BudgetedProjectionInput) -> bool {
    if input.min_dimension.is_some_and(|min| cell.dimension < min) {
        return false;
    }
    if input.max_dimension.is_some_and(|max| cell.dimension > max) {
        return false;
    }
    true
}

fn matches_cell_types(cell: &Cell, input: &BudgetedProjectionInput) -> bool {
    if !input.allowed_cell_types.is_empty()
        && !input
            .allowed_cell_types
            .iter()
            .any(|t| t == &cell.cell_type)
    {
        return false;
    }
    !input
        .excluded_cell_types
        .iter()
        .any(|t| t == &cell.cell_type)
}

fn matches_contexts(cell: &Cell, input: &BudgetedProjectionInput) -> bool {
    if input.allowed_context_ids.is_empty() {
        return true;
    }
    cell.context_ids
        .iter()
        .any(|ctx| input.allowed_context_ids.contains(ctx))
}

pub(super) fn filter_cells_map(
    cells: BTreeMap<Id, Cell>,
    input: &BudgetedProjectionInput,
) -> BTreeMap<Id, Cell> {
    cells
        .into_iter()
        .filter(|(_, cell)| matches_projection_filters(cell, input))
        .collect()
}

pub(super) fn load_incidences_batched<S: SpaceReader + ?Sized>(
    store: &S,
    input: &BudgetedProjectionInput,
    cell_ids: &[Id],
) -> Result<BTreeMap<Id, Vec<higher_graphen_structure::space::Incidence>>> {
    let mut out = BTreeMap::new();
    for chunk in cell_ids.chunks(BATCH_CHUNK_SIZE) {
        let batch = store.incident_edges_batch(
            &input.space_id,
            chunk,
            input.direction,
            &input.relation_types,
        )?;
        out.extend(batch);
    }
    Ok(out)
}

pub(super) fn build_information_loss(
    item_budget: usize,
    included_cell_ids: &[Id],
    omitted_cell_ids: &[Id],
) -> Result<Vec<crate::InformationLoss>> {
    if !omitted_cell_ids.is_empty() {
        let description = format!(
            "omitted {} scoped cell(s) under item_budget {item_budget}",
            omitted_cell_ids.len()
        );
        return Ok(vec![crate::InformationLoss::declared(
            description,
            omitted_cell_ids.iter().cloned(),
        )?]);
    }
    if !included_cell_ids.is_empty() {
        return Ok(vec![crate::InformationLoss::declared(
            "projected cell entries summarize cell metadata without full incidence payloads",
            included_cell_ids.iter().cloned(),
        )?]);
    }
    Ok(Vec::new())
}

pub(super) fn build_loss_report(
    projection_id: &Id,
    entries: &[super::BudgetedProjectionEntry],
    included_cell_ids: &[Id],
    eligible_ids: &[Id],
    omitted_cell_ids: &[Id],
    information_loss: &[crate::InformationLoss],
) -> Result<crate::ProjectionLossReport> {
    if entries.is_empty() {
        return Ok(empty_entries_loss_report(
            projection_id,
            eligible_ids,
            omitted_cell_ids,
        ));
    }
    let output_keys: Vec<String> = entries
        .iter()
        .map(|entry| entry.cell_id.as_str().to_owned())
        .collect();
    let kv_entries = entries
        .iter()
        .map(|entry| {
            crate::ProjectionEntry::new(
                entry.cell_id.as_str(),
                format!(
                    "dimension={};cell_type={};rank={}",
                    entry.dimension, entry.cell_type, entry.priority_rank
                ),
                [entry.cell_id.clone()],
            )
        })
        .collect::<Result<Vec<_>>>()?;
    let result = crate::ProjectionResult::new(
        projection_id.clone(),
        crate::ProjectionAudience::AiAgent,
        crate::ProjectionPurpose::QueryResult,
        crate::OutputSchema::key_value(output_keys)?,
        crate::RendererKind::Structured,
        crate::ProjectionOutput::key_value(kv_entries)?,
        included_cell_ids.iter().cloned(),
        information_loss.iter().cloned(),
    )?;
    Ok(crate::measure_projection_loss(&result, eligible_ids))
}

fn empty_entries_loss_report(
    projection_id: &Id,
    eligible_ids: &[Id],
    omitted_cell_ids: &[Id],
) -> crate::ProjectionLossReport {
    let source_cardinality_basis = if eligible_ids.is_empty() {
        crate::ProjectionSourceCardinalityBasis::RepresentedSourceUnion
    } else {
        crate::ProjectionSourceCardinalityBasis::EligibleSourceUniverse
    };
    crate::ProjectionLossReport {
        metric: crate::ProjectionLossMetric {
            projection_id: projection_id.clone(),
            metric_kind: crate::ProjectionLossMetricKind::FiniteStructural,
            source_cardinality_basis,
            source_cardinality: eligible_ids.len(),
            projected_cardinality: 0,
            collapsed_pair_count: 0,
            distinguished_pair_count: 0,
            omitted_source_ids: omitted_cell_ids.to_vec(),
            ambiguity_score: 0.0,
            declared_loss_source_ids: omitted_cell_ids.to_vec(),
        },
        ambiguity: crate::ProjectionAmbiguityReport {
            projection_id: projection_id.clone(),
            ambiguous_output_ids: Vec::new(),
            collapsed_source_groups: Vec::new(),
            missing_loss_declarations: Vec::new(),
            risk_severity: higher_graphen_core::Severity::Low,
            obstructions: Vec::new(),
        },
    }
}
