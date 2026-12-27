//! Handlers for Evidence, Info Theory & Optimization primitives (#32):
//! `causal`, `prover`, `optimization`, `mdl`, `projection`.

use super::{
    domain_error, parse_input, space_input::build_in_memory_space, space_input::SpaceSpec,
    strip_object_field, to_json_value, to_value_vec, PrimitiveEnvelope,
};
use crate::cli_error::CliError;
use higher_graphen_core::Id;
use higher_graphen_evidence::{
    causal::CausalGraph,
    confidence::{update_confidence, ConfidenceUpdateInput},
    prover::{FiniteProver, ProverAdapter, ProverProblem, ResourceLimits, SolveStatus},
};
use higher_graphen_projection::{project_budgeted_in, BudgetedProjectionInput};
use higher_graphen_reasoning::optimization::{
    solve_minimum_hitting_set, solve_pareto_optimization, solve_submodular_knapsack,
    HittingSetProblem, OptimizationProblem, SubmodularProblem,
};
use higher_graphen_structure::space::{
    mdl::{summarize_graph_mdl_in, MdlSummaryInput},
    traversal::TraversalDirection,
    Dimension,
};
use serde::Deserialize;
use serde_json::json;
use std::collections::BTreeMap;

#[derive(Debug, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
enum CausalRequest {
    AssessPair {
        graph: CausalGraph,
        cause_id: Id,
        effect_id: Id,
    },
    AssessClaim {
        graph: CausalGraph,
        claim_id: Id,
    },
    UpdateConfidence {
        input: ConfidenceUpdateInput,
    },
}

pub(crate) fn run_causal(raw: &str, _compact: bool) -> Result<PrimitiveEnvelope, CliError> {
    let req: CausalRequest = parse_input("causal", raw)?;
    match req {
        CausalRequest::AssessPair {
            graph,
            cause_id,
            effect_id,
        } => {
            let assessment = graph
                .assess_pair(&cause_id, &effect_id)
                .map_err(|e| domain_error("causal", e.to_string()))?;
            let obs = to_value_vec("causal", &assessment.obstructions)?;
            let mut result = to_json_value("causal", &assessment)?;
            strip_object_field(&mut result, "obstructions");
            let status = if obs.is_empty() {
                "consistent"
            } else {
                "obstructed"
            };
            let msg = format!(
                "Causal assessment ({cause_id} -> {effect_id}): status={:?}, obstructions={}.",
                assessment.status,
                obs.len()
            );
            Ok(
                PrimitiveEnvelope::new("causal", "assess_pair", status, "exact", msg, result)
                    .with_obstructions(obs),
            )
        }
        CausalRequest::AssessClaim { graph, claim_id } => {
            let assessment = graph
                .assess_claim(&claim_id)
                .map_err(|e| domain_error("causal", e.to_string()))?;
            let obs = to_value_vec("causal", &assessment.obstructions)?;
            let mut result = to_json_value("causal", &assessment)?;
            strip_object_field(&mut result, "obstructions");
            let status = if obs.is_empty() {
                "consistent"
            } else {
                "obstructed"
            };
            let msg = format!(
                "Causal claim {claim_id}: status={:?}, obstructions={}.",
                assessment.status,
                obs.len()
            );
            Ok(
                PrimitiveEnvelope::new("causal", "assess_claim", status, "exact", msg, result)
                    .with_obstructions(obs),
            )
        }
        CausalRequest::UpdateConfidence { input } => {
            let record =
                update_confidence(input).map_err(|e| domain_error("causal", e.to_string()))?;
            let result = to_json_value("causal", &record)?;
            let msg = format!(
                "Updated confidence: posterior={:.4} (unreviewed record).",
                record.posterior.value()
            );
            Ok(PrimitiveEnvelope::new(
                "causal",
                "update_confidence",
                "consistent",
                "exact",
                msg,
                result,
            ))
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ProverRequest {
    problem: ProverProblem,
    #[serde(default)]
    limits: Option<ResourceLimits>,
}

pub(crate) fn run_prover(raw: &str, _compact: bool) -> Result<PrimitiveEnvelope, CliError> {
    let req: ProverRequest = parse_input("prover", raw)?;
    let prover = FiniteProver::new(req.limits.unwrap_or_default());
    let report = prover
        .solve(&req.problem)
        .map_err(|e| domain_error("prover", e.to_string()))?;
    let (status, determinism) = match report.status() {
        SolveStatus::Satisfiable => ("consistent", "exact"),
        SolveStatus::Unsatisfiable => ("obstructed", "exact"),
        SolveStatus::Unknown | SolveStatus::Unsupported => ("unknown", "bounded"),
    };
    let result = to_json_value("prover", &report)?;
    let msg = format!("Finite prover status={:?}.", report.status());
    Ok(PrimitiveEnvelope::new(
        "prover",
        "solve",
        status,
        determinism,
        msg,
        result,
    ))
}

#[derive(Debug, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
enum OptimizationRequest {
    Pareto { problem: OptimizationProblem },
    HittingSet { problem: HittingSetProblem },
    Submodular { problem: SubmodularProblem },
}

pub(crate) fn run_optimization(raw: &str, _compact: bool) -> Result<PrimitiveEnvelope, CliError> {
    let req: OptimizationRequest = parse_input("optimization", raw)?;
    match req {
        OptimizationRequest::Pareto { problem } => {
            let report = solve_pareto_optimization(&problem)
                .map_err(|e| domain_error("optimization", e.to_string()))?;
            let result = to_json_value("optimization", &report)?;
            let msg = format!(
                "Pareto optimization: status={:?}, frontier={}, selected={}.",
                report.status,
                report.pareto_frontier.len(),
                report.selected_candidate_ids.len()
            );
            Ok(PrimitiveEnvelope::new(
                "optimization",
                "pareto",
                "consistent",
                "exact",
                msg,
                result,
            ))
        }
        OptimizationRequest::HittingSet { problem } => {
            let report = solve_minimum_hitting_set(&problem)
                .map_err(|e| domain_error("optimization", e.to_string()))?;
            let result = to_json_value("optimization", &report)?;
            let determinism = if report.exact { "exact" } else { "bounded" };
            let msg = format!(
                "Minimum hitting set: {} item(s), total_cost={}, exact={}.",
                report.selected_ids.len(),
                report.total_cost,
                report.exact
            );
            Ok(PrimitiveEnvelope::new(
                "optimization",
                "hitting_set",
                "consistent",
                determinism,
                msg,
                result,
            ))
        }
        OptimizationRequest::Submodular { problem } => {
            let report = solve_submodular_knapsack(&problem)
                .map_err(|e| domain_error("optimization", e.to_string()))?;
            let result = to_json_value("optimization", &report)?;
            let msg = format!(
                "Submodular knapsack: {} selected, total_gain={:.4}, total_cost={:.4}.",
                report.selected_ids.len(),
                report.total_gain,
                report.total_cost
            );
            Ok(PrimitiveEnvelope::new(
                "optimization",
                "submodular",
                "consistent",
                "bounded",
                msg,
                result,
            ))
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct MdlRequest {
    space: SpaceSpec,
    seed_cell_ids: Vec<Id>,
    #[serde(default)]
    relation_types: Vec<String>,
    #[serde(default = "default_max_cells")]
    max_cells: usize,
    #[serde(default = "default_max_supernodes")]
    max_supernodes: usize,
    #[serde(default = "default_max_merges")]
    max_merges: usize,
}

fn default_max_cells() -> usize {
    128
}
fn default_max_supernodes() -> usize {
    16
}
fn default_max_merges() -> usize {
    64
}

pub(crate) fn run_mdl(raw: &str, compact: bool) -> Result<PrimitiveEnvelope, CliError> {
    let req: MdlRequest = parse_input("mdl", raw)?;
    let built = build_in_memory_space("mdl", &req.space)?;
    let input = MdlSummaryInput {
        space_id: built.space_id,
        seed_cell_ids: req.seed_cell_ids,
        relation_types: req.relation_types,
        max_cells: req.max_cells,
        max_supernodes: req.max_supernodes,
        max_merges: req.max_merges,
    };
    let report = summarize_graph_mdl_in(&built.store, &input)
        .map_err(|e| domain_error("mdl", e.to_string()))?;
    let obs: Vec<_> = report
        .obstructions
        .iter()
        .map(|s| json!({ "reason": s }))
        .collect();
    let mut result = to_json_value("mdl", &report)?;
    strip_object_field(&mut result, "obstructions");
    let mut omitted = Vec::new();
    if compact {
        for key in ["positive_corrections", "negative_corrections"] {
            if strip_object_field(&mut result, key) {
                omitted.push(if key == "positive_corrections" {
                    "result.positive_corrections"
                } else {
                    "result.negative_corrections"
                });
            }
        }
    }
    let determinism = if report.truncated { "bounded" } else { "exact" };
    let msg = format!(
        "MDL summary: {} supernode(s), ratio={:.3}, truncated={}.",
        report.supernodes.len(),
        report.compression_ratio,
        report.truncated
    );
    Ok(
        PrimitiveEnvelope::new("mdl", "summarize", "consistent", determinism, msg, result)
            .with_obstructions(obs)
            .with_information_loss(omitted),
    )
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ProjectionRequest {
    space: SpaceSpec,
    #[serde(default)]
    projection_id: Option<Id>,
    #[serde(default)]
    seed_cell_ids: Vec<Id>,
    #[serde(default)]
    relation_types: Vec<String>,
    #[serde(default)]
    direction: Option<TraversalDirection>,
    #[serde(default)]
    max_depth: Option<usize>,
    item_budget: usize,
    #[serde(default)]
    allowed_cell_types: Vec<String>,
    #[serde(default)]
    excluded_cell_types: Vec<String>,
    #[serde(default)]
    allowed_context_ids: Vec<Id>,
    #[serde(default)]
    min_dimension: Option<Dimension>,
    #[serde(default)]
    max_dimension: Option<Dimension>,
    #[serde(default)]
    custom_scores: BTreeMap<Id, u64>,
}

pub(crate) fn run_projection(raw: &str, compact: bool) -> Result<PrimitiveEnvelope, CliError> {
    let req: ProjectionRequest = parse_input("projection", raw)?;
    let built = build_in_memory_space("projection", &req.space)?;
    let input = BudgetedProjectionInput {
        space_id: built.space_id,
        projection_id: req.projection_id,
        complex_id: None,
        seed_cell_ids: req.seed_cell_ids,
        relation_types: req.relation_types,
        direction: req.direction.unwrap_or(TraversalDirection::Both),
        max_depth: req.max_depth,
        item_budget: req.item_budget,
        allowed_cell_types: req.allowed_cell_types,
        excluded_cell_types: req.excluded_cell_types,
        allowed_context_ids: req.allowed_context_ids,
        min_dimension: req.min_dimension,
        max_dimension: req.max_dimension,
        custom_scores: req.custom_scores,
    };
    let report = project_budgeted_in(&built.store, &input)
        .map_err(|e| domain_error("projection", e.to_string()))?;
    let mut result = to_json_value("projection", &report)?;
    let mut omitted = Vec::new();
    if compact && strip_object_field(&mut result, "entries") {
        omitted.push("result.entries");
    }
    let determinism = if report.truncated { "bounded" } else { "exact" };
    let msg = format!(
        "Budgeted projection: included={}/{}, omitted={}, coverage={:.3}.",
        report.included_cell_ids.len(),
        report.eligible_cell_count,
        report.omitted_count,
        report.coverage_ratio
    );
    Ok(PrimitiveEnvelope::new(
        "projection",
        "budgeted",
        "consistent",
        determinism,
        msg,
        result,
    )
    .with_information_loss(omitted))
}
