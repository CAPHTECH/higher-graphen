//! Handlers for `constraint` (difference, interval, Allen) and `voi` primitives.

use super::{
    domain_error, parse_input, strip_object_field, to_json_value, to_value_vec, PrimitiveEnvelope,
};
use crate::cli_error::CliError;
use higher_graphen_core::{Confidence, Id, Provenance, ReviewStatus, SourceRef};
use higher_graphen_reasoning::{
    constraint::{
        check_allen_network, propagate_intervals, solve_difference_constraints, AllenBase,
        AllenEdge, AllenNetwork, AllenRelationSet, DifferenceSystem, IntervalProblem,
    },
    uncertainty::{
        score_multi_claim_information_gain, InformationGainOptions, ObservationAction,
        UncertaintyState,
    },
};
use serde::Deserialize;
use serde_json::json;
use std::collections::BTreeMap;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct AllenEdgeInput {
    id: Id,
    from: Id,
    to: Id,
    relations: Vec<AllenBase>,
    #[serde(default)]
    source: Option<SourceRef>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct AllenNetworkInput {
    #[serde(default)]
    space_id: Option<Id>,
    #[serde(default)]
    intervals: Vec<Id>,
    #[serde(default)]
    edges: Vec<AllenEdgeInput>,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
enum ConstraintRequest {
    Difference { system: DifferenceSystem },
    Interval { problem: IntervalProblem },
    Allen { network: AllenNetworkInput },
}

pub(crate) fn run_constraint(raw: &str, compact: bool) -> Result<PrimitiveEnvelope, CliError> {
    let req: ConstraintRequest = parse_input("constraint", raw)?;
    match req {
        ConstraintRequest::Difference { system } => run_difference(&system),
        ConstraintRequest::Interval { problem } => run_interval(&problem),
        ConstraintRequest::Allen { network } => run_allen(network, compact),
    }
}

fn run_difference(system: &DifferenceSystem) -> Result<PrimitiveEnvelope, CliError> {
    let report = solve_difference_constraints(system)
        .map_err(|e| domain_error("constraint", e.to_string()))?;
    let status = if report.satisfiable {
        "consistent"
    } else {
        "obstructed"
    };
    let summary = match &report.negative_cycle {
        Some(cycle) => format!(
            "Unsatisfiable difference constraints: negative cycle of {} edge(s), total_weight={}.",
            cycle.constraint_ids.len(),
            cycle.total_weight
        ),
        None => format!(
            "Satisfiable difference constraints across {} variable(s).",
            report.assignment.as_ref().map_or(0, BTreeMap::len)
        ),
    };
    let obs = to_value_vec("constraint", &report.obstructions)?;
    let mut result = to_json_value("constraint", &report)?;
    strip_object_field(&mut result, "obstructions");
    Ok(
        PrimitiveEnvelope::new("constraint", "difference", status, "exact", summary, result)
            .with_obstructions(obs),
    )
}

fn run_interval(problem: &IntervalProblem) -> Result<PrimitiveEnvelope, CliError> {
    let report =
        propagate_intervals(problem).map_err(|e| domain_error("constraint", e.to_string()))?;
    let status = if report.consistent {
        "consistent"
    } else {
        "obstructed"
    };
    let obs = to_value_vec("constraint", &report.obstructions)?;
    let mut result = to_json_value("constraint", &report)?;
    strip_object_field(&mut result, "obstructions");
    let summary = if report.consistent {
        format!(
            "Interval CSP is arc-consistent across {} variable(s).",
            report.domains.len()
        )
    } else {
        format!(
            "Interval CSP inconsistent: {} obstruction(s).",
            report.obstructions.len()
        )
    };
    Ok(
        PrimitiveEnvelope::new("constraint", "interval", status, "exact", summary, result)
            .with_obstructions(obs),
    )
}

fn run_allen(input: AllenNetworkInput, compact: bool) -> Result<PrimitiveEnvelope, CliError> {
    let edges = input
        .edges
        .into_iter()
        .map(|edge| AllenEdge {
            id: edge.id,
            from: edge.from,
            to: edge.to,
            relations: AllenRelationSet::from_bases(&edge.relations),
            source: edge.source,
        })
        .collect();
    let network = AllenNetwork {
        space_id: input.space_id,
        intervals: input.intervals,
        edges,
    };
    let report =
        check_allen_network(&network).map_err(|e| domain_error("constraint", e.to_string()))?;
    let status = if report.path_consistent {
        "consistent"
    } else {
        "obstructed"
    };
    let summary = match &report.conflict_witness {
        Some(w) => format!(
            "Allen network inconsistent on triple ({}, {}, {}).",
            w.i, w.j, w.k
        ),
        None => format!(
            "Allen network is path-consistent across {} pair(s).",
            report.tightened.len()
        ),
    };
    let obs = to_value_vec("constraint", &report.obstructions)?;
    let mut result = json!({
        "path_consistent": report.path_consistent,
        "conflict_witness": report.conflict_witness,
    });
    let mut omitted = Vec::new();
    if compact {
        omitted.push("result.tightened");
    } else {
        let readable_tightened: BTreeMap<String, Vec<AllenBase>> = report
            .tightened
            .iter()
            .map(|((from, to), set)| (format!("{from}->{to}"), decode_allen_set(*set)))
            .collect();
        if let Some(obj) = result.as_object_mut() {
            obj.insert(
                "tightened".to_owned(),
                to_json_value("constraint", &readable_tightened)?,
            );
        }
    }
    Ok(
        PrimitiveEnvelope::new("constraint", "allen", status, "exact", summary, result)
            .with_obstructions(obs)
            .with_information_loss(omitted),
    )
}

fn decode_allen_set(set: AllenRelationSet) -> Vec<AllenBase> {
    AllenBase::ALL
        .into_iter()
        .filter(|base| set.contains(*base))
        .collect()
}

fn default_evidence_kind() -> String {
    "observation".to_owned()
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct VoiActionInput {
    id: Id,
    target_claim_ids: Vec<Id>,
    #[serde(default = "default_evidence_kind")]
    expected_evidence_kind: String,
    estimated_cost: f64,
    #[serde(default)]
    expected_posterior_confidence: Option<Confidence>,
    #[serde(default)]
    blocked_by_policy_ids: Vec<Id>,
    #[serde(default)]
    review_status: ReviewStatus,
    #[serde(default)]
    provenance: Option<Provenance>,
}

impl From<VoiActionInput> for ObservationAction {
    fn from(input: VoiActionInput) -> Self {
        Self {
            id: input.id,
            target_claim_ids: input.target_claim_ids,
            expected_evidence_kind: input.expected_evidence_kind,
            estimated_cost: input.estimated_cost,
            expected_posterior_confidence: input.expected_posterior_confidence,
            blocked_by_policy_ids: input.blocked_by_policy_ids,
            review_status: input.review_status,
            provenance: input.provenance,
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct VoiOptionsInput {
    #[serde(default = "default_cost_normalizer")]
    cost_normalizer: f64,
    #[serde(default)]
    cost_budget: Option<f64>,
    #[serde(default = "default_threshold")]
    decision_threshold: f64,
    #[serde(default)]
    max_recommended_actions: Option<usize>,
}

fn default_cost_normalizer() -> f64 {
    1.0
}

fn default_threshold() -> f64 {
    0.5
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct VoiRequest {
    claims: Vec<UncertaintyState>,
    actions: Vec<VoiActionInput>,
    #[serde(default)]
    options: Option<VoiOptionsInput>,
}

pub(crate) fn run_voi(raw: &str, compact: bool) -> Result<PrimitiveEnvelope, CliError> {
    let req: VoiRequest = parse_input("voi", raw)?;
    let opts = build_voi_options(req.options)?;
    let actions: Vec<ObservationAction> = req.actions.into_iter().map(Into::into).collect();
    let report = score_multi_claim_information_gain(&req.claims, &actions, &opts)
        .map_err(|e| domain_error("voi", e.to_string()))?;
    let all_obstructions: Vec<_> = report
        .claim_reports
        .iter()
        .flat_map(|r| r.obstructions.iter())
        .collect();
    let top = report.recommended_action_ids.first().and_then(|id| {
        report
            .aggregate_action_scores
            .iter()
            .find(|s| &s.action_id == id)
    });
    let summary = match top {
        Some(score) => format!(
            "Top VOI action: {} (net_value={:.4}, total_gain={:.4}, norm_cost={:.4}).",
            score.action_id,
            score.net_value,
            score.total_expected_information_gain,
            score.normalized_observation_cost
        ),
        None => format!(
            "No positive-net-value observation action recommended ({} obstruction(s)).",
            all_obstructions.len()
        ),
    };
    let obs = to_value_vec("voi", &all_obstructions)?;
    let unreviewed = report
        .recommended_action_ids
        .iter()
        .map(|id| json!({ "action_id": id, "review_status": "unreviewed" }))
        .collect();
    let mut result = to_json_value("voi", &report)?;
    let mut omitted = Vec::new();
    if compact && strip_object_field(&mut result, "claim_reports") {
        omitted.push("result.claim_reports");
    }
    Ok(
        PrimitiveEnvelope::new("voi", "multi_claim", "consistent", "exact", summary, result)
            .with_obstructions(obs)
            .with_unreviewed(unreviewed)
            .with_information_loss(omitted),
    )
}

fn build_voi_options(input: Option<VoiOptionsInput>) -> Result<InformationGainOptions, CliError> {
    let mut opts = InformationGainOptions::new();
    let Some(inp) = input else {
        return Ok(opts);
    };
    let threshold =
        Confidence::new(inp.decision_threshold).map_err(|e| domain_error("voi", e.to_string()))?;
    opts = opts
        .with_cost_normalizer(inp.cost_normalizer)
        .map_err(|e| domain_error("voi", e.to_string()))?
        .with_decision_threshold(threshold);
    if let Some(budget) = inp.cost_budget {
        opts = opts
            .with_cost_budget(budget)
            .map_err(|e| domain_error("voi", e.to_string()))?;
    }
    if let Some(limit) = inp.max_recommended_actions {
        opts = opts.with_max_recommended_actions(limit);
    }
    Ok(opts)
}
