//! Handlers for Algebra & Incremental primitives (#30):
//! `semiring`, `tropical`, `order`, `fca`, `egraph`, `dbsp`.

use super::{
    domain_error, parse_input, space_input::build_in_memory_space, space_input::SpaceSpec,
    strip_object_field, to_json_value, to_value_vec, PrimitiveEnvelope,
};
use crate::cli_error::CliError;
use higher_graphen_core::Id;
use higher_graphen_structure::space::{
    dbsp::{equijoin, IncrementalTransitiveClosure},
    egraph::compute_quotient_from_signatures,
    fca::{compute_concept_lattice, FormalContext},
    order::{FiniteOrderRelationSet, OrderCheckStatus, OrderRelation},
    semiring::{
        solve_semiring_paths_in, ConfidenceWeight, SemiringPathInput, TropicalWeight, WhyProvenance,
    },
    traversal::TraversalDirection,
    tropical::{karp_max_cycle_mean, solve_dag_critical_path, DirectedWeightedGraph},
    zset::ZSet,
};
use serde::Deserialize;
use serde_json::json;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
enum SemiringMode {
    #[default]
    TropicalMin,
    Confidence,
    WhyProvenance,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct SemiringRequest {
    #[serde(default)]
    mode: SemiringMode,
    space: SpaceSpec,
    seed_cell_ids: Vec<Id>,
    #[serde(default)]
    relation_types: Vec<String>,
    #[serde(default)]
    direction: Option<TraversalDirection>,
    #[serde(default = "default_depth_8")]
    max_depth: usize,
    #[serde(default = "default_cells_256")]
    max_cells: usize,
}

fn default_depth_8() -> usize {
    8
}

fn default_cells_256() -> usize {
    256
}

pub(crate) fn run_semiring(raw: &str, compact: bool) -> Result<PrimitiveEnvelope, CliError> {
    let req: SemiringRequest = parse_input("semiring", raw)?;
    let built = build_in_memory_space("semiring", &req.space)?;
    let input = SemiringPathInput {
        space_id: built.space_id,
        seed_cell_ids: req.seed_cell_ids,
        relation_types: req.relation_types,
        direction: req.direction.unwrap_or(TraversalDirection::Outgoing),
        max_depth: req.max_depth,
        max_cells: req.max_cells,
    };
    let weights = built.edge_weights;
    let (mode, converged, reachable_count, mut result) = match req.mode {
        SemiringMode::TropicalMin => {
            let report = solve_semiring_paths_in(&built.store, &input, |inc| {
                let w = weights.get(&inc.id).copied().unwrap_or(1.0);
                TropicalWeight(Some(w.max(0.0).round() as u64))
            })
            .map_err(|e| domain_error("semiring", e.to_string()))?;
            (
                "tropical_min",
                report.converged,
                report.values.len(),
                to_json_value("semiring", &report)?,
            )
        }
        SemiringMode::Confidence => {
            let report = solve_semiring_paths_in(&built.store, &input, |inc| {
                let w = weights.get(&inc.id).copied().unwrap_or(1.0);
                ConfidenceWeight::from_f64(w)
            })
            .map_err(|e| domain_error("semiring", e.to_string()))?;
            (
                "confidence",
                report.converged,
                report.values.len(),
                to_json_value("semiring", &report)?,
            )
        }
        SemiringMode::WhyProvenance => {
            let report = solve_semiring_paths_in(&built.store, &input, |inc| {
                WhyProvenance::witness(inc.id.clone())
            })
            .map_err(|e| domain_error("semiring", e.to_string()))?;
            (
                "why_provenance",
                report.converged,
                report.values.len(),
                to_json_value("semiring", &report)?,
            )
        }
    };
    let mut omitted = Vec::new();
    if compact && strip_object_field(&mut result, "values") {
        omitted.push("result.values");
    }
    let msg = format!(
        "Semiring ({mode}) solved {reachable_count} reachable cell(s), converged={converged}."
    );
    Ok(PrimitiveEnvelope::new(
        "semiring",
        mode,
        "consistent",
        if converged { "exact" } else { "bounded" },
        msg,
        result,
    )
    .with_information_loss(omitted))
}

#[derive(Debug, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
enum TropicalRequest {
    MaxCycleMean { graph: DirectedWeightedGraph },
    DagCriticalPath { graph: DirectedWeightedGraph },
}

pub(crate) fn run_tropical(raw: &str, compact: bool) -> Result<PrimitiveEnvelope, CliError> {
    let req: TropicalRequest = parse_input("tropical", raw)?;
    match req {
        TropicalRequest::MaxCycleMean { graph } => {
            let report =
                karp_max_cycle_mean(&graph).map_err(|e| domain_error("tropical", e.to_string()))?;
            let result = to_json_value("tropical", &report)?;
            let msg = match &report.lambda_max {
                Some(mean) => format!(
                    "Tropical max cycle mean = {}/{} across {} SCC(s).",
                    mean.numerator(),
                    mean.denominator(),
                    report.component_results.len()
                ),
                None => "Graph is acyclic (no directed cycle mean).".to_owned(),
            };
            Ok(PrimitiveEnvelope::new(
                "tropical",
                "max_cycle_mean",
                "consistent",
                "exact",
                msg,
                result,
            ))
        }
        TropicalRequest::DagCriticalPath { graph } => {
            let report = solve_dag_critical_path(&graph)
                .map_err(|e| domain_error("tropical", e.to_string()))?;
            let mut result = to_json_value("tropical", &report)?;
            let mut omitted = Vec::new();
            if compact {
                for key in ["node_schedules", "edge_schedules"] {
                    if strip_object_field(&mut result, key) {
                        omitted.push(if key == "node_schedules" {
                            "result.node_schedules"
                        } else {
                            "result.edge_schedules"
                        });
                    }
                }
            }
            let sole_count = report
                .sensitivity
                .values()
                .filter(|s| s.is_sole_bottleneck)
                .count();
            let msg = format!(
                "DAG critical path makespan={}, critical_edges={}, sole_bottlenecks={sole_count}.",
                report.makespan,
                report.critical_edge_ids.len(),
            );
            Ok(PrimitiveEnvelope::new(
                "tropical",
                "dag_critical_path",
                "consistent",
                "exact",
                msg,
                result,
            )
            .with_information_loss(omitted))
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct OrderPairInput {
    #[serde(default)]
    id: Option<Id>,
    lower: Id,
    upper: Id,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct OrderRequest {
    #[serde(default)]
    space_id: Option<Id>,
    #[serde(default)]
    relation_type: Option<String>,
    pairs: Vec<OrderPairInput>,
}

pub(crate) fn run_order(raw: &str, compact: bool) -> Result<PrimitiveEnvelope, CliError> {
    let req: OrderRequest = parse_input("order", raw)?;
    let space_id = match req.space_id {
        Some(id) => id,
        None => Id::new("space:order").map_err(|e| domain_error("order", e.to_string()))?,
    };
    let rel_type = req.relation_type.unwrap_or_else(|| "leq".to_owned());
    let mut elements = std::collections::BTreeSet::new();
    for pair in &req.pairs {
        elements.insert(pair.lower.clone());
        elements.insert(pair.upper.clone());
    }
    let set_id = Id::new("order:set").map_err(|e| domain_error("order", e.to_string()))?;
    let mut set = FiniteOrderRelationSet::new(set_id, space_id.clone(), &rel_type, elements)
        .map_err(|e| domain_error("order", e.to_string()))?;
    for (idx, pair) in req.pairs.into_iter().enumerate() {
        let rel_id = match pair.id {
            Some(id) => id,
            None => {
                Id::new(format!("ord:{idx}")).map_err(|e| domain_error("order", e.to_string()))?
            }
        };
        let rel = OrderRelation::new(rel_id, space_id.clone(), &rel_type, pair.lower, pair.upper)
            .map_err(|e| domain_error("order", e.to_string()))?;
        set.relations.push(rel);
    }
    let report = set
        .analyze()
        .map_err(|e| domain_error("order", e.to_string()))?;
    let obs = to_value_vec("order", &report.obstructions)?;
    let mut result = to_json_value("order", &report)?;
    strip_object_field(&mut result, "obstructions");
    let mut omitted = Vec::new();
    if compact && strip_object_field(&mut result, "incomparable_pairs") {
        omitted.push("result.incomparable_pairs");
    }
    let status = if report.status == OrderCheckStatus::PartialOrder {
        "consistent"
    } else {
        "obstructed"
    };
    let msg = format!(
        "Order check status={:?}, antisymmetry_violations={}, obstructions={}.",
        report.status,
        report.antisymmetry_violations.len(),
        obs.len()
    );
    Ok(
        PrimitiveEnvelope::new("order", "analyze", status, "exact", msg, result)
            .with_obstructions(obs)
            .with_information_loss(omitted),
    )
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct FcaRequest {
    context: FormalContext,
    #[serde(default = "default_cells_256")]
    max_concepts: usize,
}

pub(crate) fn run_fca(raw: &str, compact: bool) -> Result<PrimitiveEnvelope, CliError> {
    let req: FcaRequest = parse_input("fca", raw)?;
    let report = compute_concept_lattice(&req.context, req.max_concepts)
        .map_err(|e| domain_error("fca", e.to_string()))?;
    let obs: Vec<_> = report
        .obstructions
        .iter()
        .map(|s| json!({ "reason": s }))
        .collect();
    let mut result = to_json_value("fca", &report)?;
    strip_object_field(&mut result, "obstructions");
    let mut omitted = Vec::new();
    if compact && strip_object_field(&mut result, "concepts") {
        omitted.push("result.concepts");
    }
    let msg = format!(
        "FCA lattice: {} concept(s), {} Hasse edge(s), {} obj / {} attr equiv group(s), truncated={}.",
        report.concepts.len(),
        report.hasse_edges.len(),
        report.object_equivalence_groups.len(),
        report.attribute_equivalence_groups.len(),
        report.truncated
    );
    Ok(PrimitiveEnvelope::new(
        "fca",
        "lattice",
        "consistent",
        if report.truncated { "bounded" } else { "exact" },
        msg,
        result,
    )
    .with_obstructions(obs)
    .with_information_loss(omitted))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct EGraphRequest {
    signatures: BTreeMap<Id, (String, Vec<Id>)>,
    #[serde(default)]
    explicit_equivalences: Vec<(Id, Id)>,
}

pub(crate) fn run_egraph(raw: &str, _compact: bool) -> Result<PrimitiveEnvelope, CliError> {
    let req: EGraphRequest = parse_input("egraph", raw)?;
    let report = compute_quotient_from_signatures(&req.signatures, &req.explicit_equivalences);
    let result = to_json_value("egraph", &report)?;
    let msg = format!(
        "E-graph quotient: {} -> {} class(es) ({} collapsed).",
        report.original_cell_count, report.quotient_cell_count, report.collapsed_cell_count
    );
    Ok(PrimitiveEnvelope::new(
        "egraph",
        "quotient",
        "consistent",
        "exact",
        msg,
        result,
    ))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct EdgeDeltaInput {
    from: Id,
    to: Id,
    weight: i64,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct KvWeightInput {
    key: String,
    value: String,
    weight: i64,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
enum DbspRequest {
    TransitiveClosure {
        #[serde(default = "default_depth_8")]
        max_depth: usize,
        #[serde(default)]
        initial_edges: Vec<(Id, Id)>,
        #[serde(default)]
        deltas: Vec<EdgeDeltaInput>,
    },
    Equijoin {
        left: Vec<KvWeightInput>,
        right: Vec<KvWeightInput>,
    },
}

pub(crate) fn run_dbsp(raw: &str, _compact: bool) -> Result<PrimitiveEnvelope, CliError> {
    let req: DbspRequest = parse_input("dbsp", raw)?;
    match req {
        DbspRequest::TransitiveClosure {
            max_depth,
            initial_edges,
            deltas,
        } => {
            let mut tc = IncrementalTransitiveClosure::from_edges(max_depth, initial_edges);
            let delta =
                ZSet::from_iter_weights(deltas.into_iter().map(|d| ((d.from, d.to), d.weight)));
            let changed = tc.apply_edge_delta(&delta);
            let reachable: Vec<_> = tc
                .reach_counts
                .iter()
                .map(|((from, to), count)| json!({ "from": from, "to": to, "count": count }))
                .collect();
            let active_edges: Vec<_> = tc
                .edges
                .iter()
                .map(|((from, to), w)| json!({ "from": from, "to": to, "weight": w }))
                .collect();
            let changed_pairs: Vec<_> = changed
                .into_iter()
                .map(|(from, to)| json!({ "from": from, "to": to }))
                .collect();
            let msg = format!(
                "DBSP transitive closure: {} active edge(s), {} reachable pair(s), {} changed.",
                active_edges.len(),
                reachable.len(),
                changed_pairs.len()
            );
            Ok(PrimitiveEnvelope::new(
                "dbsp",
                "transitive_closure",
                "consistent",
                "exact",
                msg,
                json!({
                    "max_depth": tc.max_depth,
                    "active_edges": active_edges,
                    "reachable": reachable,
                    "changed_pairs": changed_pairs,
                }),
            ))
        }
        DbspRequest::Equijoin { left, right } => {
            let z_left =
                ZSet::from_iter_weights(left.into_iter().map(|e| ((e.key, e.value), e.weight)));
            let z_right =
                ZSet::from_iter_weights(right.into_iter().map(|e| ((e.key, e.value), e.weight)));
            let joined = equijoin(&z_left, &z_right, |r| r.0.clone(), |r| r.0.clone());
            let rows: Vec<_> = joined
                .iter()
                .map(|(((k, lv), (_, rv)), w)| {
                    json!({ "key": k, "left_value": lv, "right_value": rv, "weight": w })
                })
                .collect();
            let msg = format!("DBSP equijoin produced {} non-zero row(s).", rows.len());
            Ok(PrimitiveEnvelope::new(
                "dbsp",
                "equijoin",
                "consistent",
                "exact",
                msg,
                json!({ "rows": rows }),
            ))
        }
    }
}
