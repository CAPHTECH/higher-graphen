//! Handlers for `slicing` and `graph_analytics` primitives (#31).

use super::{
    domain_error, parse_input, space_input::build_in_memory_space, space_input::SpaceSpec,
    strip_object_field, to_json_value, to_value_vec, PrimitiveEnvelope,
};
use crate::cli_error::CliError;
use higher_graphen_core::Id;
use higher_graphen_structure::space::{
    cochange::{analyze_cochange_hypergraph, CochangeInput},
    graph_analytics::{analyze_graph_in, GraphAnalyticsInput},
    slicing::{
        check_noninterference_in, compute_backward_slice_in, compute_post_dominators_in,
        NoninterferenceStatus,
    },
    traversal::TraversalDirection,
};
use serde::Deserialize;
use serde_json::json;

#[derive(Debug, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
enum SlicingRequest {
    PostDominators {
        space: SpaceSpec,
        root_cell_ids: Vec<Id>,
        #[serde(default)]
        relation_types: Vec<String>,
        #[serde(default = "default_max_cells")]
        max_cells: usize,
    },
    BackwardSlice {
        space: SpaceSpec,
        target_cell_ids: Vec<Id>,
        #[serde(default)]
        relation_types: Vec<String>,
        #[serde(default = "default_max_cells")]
        max_cells: usize,
    },
    Noninterference {
        space: SpaceSpec,
        high_sources: Vec<Id>,
        low_sinks: Vec<Id>,
        #[serde(default)]
        sanitizers: Vec<Id>,
        #[serde(default)]
        relation_types: Vec<String>,
        #[serde(default = "default_max_cells")]
        max_cells: usize,
    },
}

fn default_max_cells() -> usize {
    256
}

pub(crate) fn run_slicing(raw: &str, _compact: bool) -> Result<PrimitiveEnvelope, CliError> {
    let req: SlicingRequest = parse_input("slicing", raw)?;
    match req {
        SlicingRequest::PostDominators {
            space,
            root_cell_ids,
            relation_types,
            max_cells,
        } => run_post_dominators(&space, &root_cell_ids, &relation_types, max_cells),
        SlicingRequest::BackwardSlice {
            space,
            target_cell_ids,
            relation_types,
            max_cells,
        } => run_backward_slice(&space, &target_cell_ids, &relation_types, max_cells),
        SlicingRequest::Noninterference {
            space,
            high_sources,
            low_sinks,
            sanitizers,
            relation_types,
            max_cells,
        } => run_noninterference(
            &space,
            &high_sources,
            &low_sinks,
            &sanitizers,
            &relation_types,
            max_cells,
        ),
    }
}

fn run_post_dominators(
    space: &SpaceSpec,
    root_cell_ids: &[Id],
    relation_types: &[String],
    max_cells: usize,
) -> Result<PrimitiveEnvelope, CliError> {
    let built = build_in_memory_space("slicing", space)?;
    let report = compute_post_dominators_in(
        &built.store,
        &built.space_id,
        root_cell_ids,
        relation_types,
        max_cells,
    )
    .map_err(|e| domain_error("slicing", e.to_string()))?;
    let determinism = if report.truncated { "bounded" } else { "exact" };
    let mut result = to_json_value("slicing", &report)?;
    strip_object_field(&mut result, "obstructions");
    let msg = format!(
        "Post-dominators: {} exit(s), truncated={}.",
        report.exit_cell_ids.len(),
        report.truncated
    );
    Ok(PrimitiveEnvelope::new(
        "slicing",
        "post_dominators",
        "consistent",
        determinism,
        msg,
        result,
    ))
}

fn run_backward_slice(
    space: &SpaceSpec,
    target_cell_ids: &[Id],
    relation_types: &[String],
    max_cells: usize,
) -> Result<PrimitiveEnvelope, CliError> {
    let built = build_in_memory_space("slicing", space)?;
    let report = compute_backward_slice_in(
        &built.store,
        &built.space_id,
        target_cell_ids,
        relation_types,
        max_cells,
    )
    .map_err(|e| domain_error("slicing", e.to_string()))?;
    let determinism = if report.truncated { "bounded" } else { "exact" };
    let mut result = to_json_value("slicing", &report)?;
    strip_object_field(&mut result, "obstructions");
    let msg = format!(
        "Backward slice: {} cell(s), truncated={}.",
        report.slice_cell_ids.len(),
        report.truncated
    );
    Ok(PrimitiveEnvelope::new(
        "slicing",
        "backward_slice",
        "consistent",
        determinism,
        msg,
        result,
    ))
}

fn run_noninterference(
    space: &SpaceSpec,
    high_sources: &[Id],
    low_sinks: &[Id],
    sanitizers: &[Id],
    relation_types: &[String],
    max_cells: usize,
) -> Result<PrimitiveEnvelope, CliError> {
    let built = build_in_memory_space("slicing", space)?;
    let report = check_noninterference_in(
        &built.store,
        &built.space_id,
        high_sources,
        low_sinks,
        sanitizers,
        relation_types,
        max_cells,
    )
    .map_err(|e| domain_error("slicing", e.to_string()))?;
    let (status, determinism) = match report.status {
        NoninterferenceStatus::Verified => ("consistent", "exact"),
        NoninterferenceStatus::Violated => ("obstructed", "exact"),
        NoninterferenceStatus::BoundedUnknown => ("unknown", "bounded"),
    };
    let obs: Vec<_> = report
        .witness_paths
        .iter()
        .map(|path| json!({ "witness_path": path }))
        .collect();
    let mut result = to_json_value("slicing", &report)?;
    strip_object_field(&mut result, "obstructions");
    let msg = format!(
        "Noninterference status={:?}, witness_paths={}.",
        report.status,
        report.witness_paths.len()
    );
    Ok(PrimitiveEnvelope::new(
        "slicing",
        "noninterference",
        status,
        determinism,
        msg,
        result,
    )
    .with_obstructions(obs))
}

#[derive(Debug, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
enum GraphAnalyticsRequest {
    Analyze {
        space: SpaceSpec,
        #[serde(default)]
        seed_cell_ids: Vec<Id>,
        #[serde(default)]
        relation_types: Vec<String>,
        #[serde(default)]
        direction: Option<TraversalDirection>,
        #[serde(default)]
        max_depth: Option<usize>,
    },
    Cochange {
        input: CochangeInput,
    },
}

pub(crate) fn run_graph_analytics(raw: &str, compact: bool) -> Result<PrimitiveEnvelope, CliError> {
    let req: GraphAnalyticsRequest = parse_input("graph_analytics", raw)?;
    match req {
        GraphAnalyticsRequest::Analyze {
            space,
            seed_cell_ids,
            relation_types,
            direction,
            max_depth,
        } => {
            let built = build_in_memory_space("graph_analytics", &space)?;
            let input = GraphAnalyticsInput {
                space_id: built.space_id,
                seed_cell_ids,
                relation_types,
                direction: direction.unwrap_or(TraversalDirection::Outgoing),
                max_depth,
            };
            let report = analyze_graph_in(&built.store, &input)
                .map_err(|e| domain_error("graph_analytics", e.to_string()))?;
            let mut result = to_json_value("graph_analytics", &report)?;
            let mut omitted = Vec::new();
            if compact {
                for key in ["connected_components", "centrality_scores"] {
                    if strip_object_field(&mut result, key) {
                        omitted.push(if key == "connected_components" {
                            "result.connected_components"
                        } else {
                            "result.centrality_scores"
                        });
                    }
                }
            }
            let msg = format!(
                "Graph analytics: {} component(s), {} centrality score(s).",
                report.connected_components.len(),
                report.centrality_scores.len()
            );
            Ok(PrimitiveEnvelope::new(
                "graph_analytics",
                "analyze",
                "consistent",
                "exact",
                msg,
                result,
            )
            .with_information_loss(omitted))
        }
        GraphAnalyticsRequest::Cochange { input } => {
            let report = analyze_cochange_hypergraph(&input);
            let unreviewed = to_value_vec("graph_analytics", &report.hidden_couplings)?;
            let mut result = to_json_value("graph_analytics", &report)?;
            strip_object_field(&mut result, "hidden_couplings");
            let msg = format!(
                "Co-change hypergraph: {} commit(s), {} unreviewed hidden coupling candidate(s).",
                report.total_commits,
                unreviewed.len()
            );
            Ok(PrimitiveEnvelope::new(
                "graph_analytics",
                "cochange",
                "consistent",
                "exact",
                msg,
                result,
            )
            .with_unreviewed(unreviewed))
        }
    }
}
