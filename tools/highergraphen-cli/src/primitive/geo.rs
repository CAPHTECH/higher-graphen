//! Handlers for Geometry & Topology primitives (#29):
//! `topology`, `dowker`, `curvature`, `transport`, `sheaf`, `spectral`, `gluing`.

use super::{
    domain_error, parse_input, space_input::build_in_memory_space, space_input::SpaceSpec,
    strip_object_field, to_json_value, to_value_vec, PrimitiveEnvelope,
};
use crate::cli_error::CliError;
use higher_graphen_core::Id;
use higher_graphen_reasoning::sheaf::{
    analyze_sheaf_cohomology, analyze_typed_effect_sheaf, solve_sheaf_diffusion, CellularSheaf,
    EffectLayerSheafInput, SheafDiffusionInput, SheafSolveStatus,
};
use higher_graphen_structure::{
    space::{
        curvature::{
            forman_ricci_curvature, ollivier_ricci_curvature, FormanRicciInput, OllivierRicciInput,
        },
        fca::FormalContext,
        traversal::TraversalDirection,
    },
    topology::{
        dowker::{analyze_dowker_complex, DowkerInput},
        persistence_distance, summarize_complex,
        transport::{sinkhorn_transport, space_wasserstein_distance, SpaceWassersteinInput},
        PersistenceDistanceRequest,
    },
};
use serde::Deserialize;
use serde_json::json;
use std::collections::BTreeMap;

#[derive(Debug, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
enum TopologyRequest {
    Complex { space: SpaceSpec },
    Distance { request: PersistenceDistanceRequest },
}

pub(crate) fn run_topology(raw: &str, compact: bool) -> Result<PrimitiveEnvelope, CliError> {
    let req: TopologyRequest = parse_input("topology", raw)?;
    match req {
        TopologyRequest::Complex { space } => {
            let built = build_in_memory_space("topology", &space)?;
            let summary = summarize_complex(&built.store, &built.complex_id)
                .map_err(|e| domain_error("topology", e.to_string()))?;
            let result = to_json_value("topology", &summary)?;
            let msg = format!(
                "Complex homology: vertices={}, edges={}, betti_1={}, euler={}.",
                summary.vertex_count,
                summary.graph_edge_count,
                summary.first_betti_number,
                summary.homology.euler_characteristic
            );
            Ok(PrimitiveEnvelope::new(
                "topology",
                "complex",
                "consistent",
                "exact",
                msg,
                result,
            ))
        }
        TopologyRequest::Distance { request } => {
            let report = persistence_distance(&request)
                .map_err(|e| domain_error("topology", e.to_string()))?;
            let obs = to_value_vec("topology", &report.obstructions)?;
            let mut result = to_json_value("topology", &report)?;
            strip_object_field(&mut result, "obstructions");
            let mut omitted = Vec::new();
            if compact {
                strip_match_lists(&mut result, &mut omitted);
            }
            let status = if obs.is_empty() {
                "consistent"
            } else {
                "obstructed"
            };
            let msg = format!(
                "Persistence distance across {} dimension(s), max_bottleneck_doubled={}.",
                report.dimensions.len(),
                report.max_bottleneck_doubled
            );
            Ok(
                PrimitiveEnvelope::new("topology", "distance", status, "exact", msg, result)
                    .with_obstructions(obs)
                    .with_information_loss(omitted),
            )
        }
    }
}

fn strip_match_lists(result: &mut serde_json::Value, omitted: &mut Vec<&'static str>) {
    if let Some(dims) = result.get_mut("dimensions").and_then(|v| v.as_array_mut()) {
        let mut removed = false;
        for dim in dims {
            if strip_object_field(dim, "matches") {
                removed = true;
            }
        }
        if removed {
            omitted.push("result.dimensions[].matches");
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct DowkerRequest {
    context: FormalContext,
    #[serde(default = "default_64")]
    max_objects: usize,
    #[serde(default = "default_512")]
    max_simplices: usize,
}

fn default_64() -> usize {
    64
}

fn default_512() -> usize {
    512
}

pub(crate) fn run_dowker(raw: &str, _compact: bool) -> Result<PrimitiveEnvelope, CliError> {
    let req: DowkerRequest = parse_input("dowker", raw)?;
    let input = DowkerInput {
        context: req.context,
        max_objects: req.max_objects,
        max_simplices: req.max_simplices,
    };
    let report =
        analyze_dowker_complex(&input).map_err(|e| domain_error("dowker", e.to_string()))?;
    let determinism = if report.truncated { "bounded" } else { "exact" };
    let status = if report.betti_1 > 0 || report.truncated {
        "obstructed"
    } else {
        "consistent"
    };
    let obs: Vec<_> = report
        .obstructions
        .iter()
        .map(|reason| json!({ "reason": reason, "severity": "medium" }))
        .collect();
    let mut result = to_json_value("dowker", &report)?;
    strip_object_field(&mut result, "obstructions");
    let msg = format!(
        "Dowker homology: V={}, E={}, T={}, betti=({}, {}, {}), truncated={}.",
        report.vertex_count,
        report.edge_count,
        report.triangle_count,
        report.betti_0,
        report.betti_1,
        report.betti_2,
        report.truncated
    );
    Ok(
        PrimitiveEnvelope::new("dowker", "homology", status, determinism, msg, result)
            .with_obstructions(obs),
    )
}

#[derive(Debug, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
enum CurvatureRequest {
    Forman {
        input: FormanRicciInput,
    },
    Ollivier {
        space: SpaceSpec,
        #[serde(default)]
        relation_types: Vec<String>,
        #[serde(default = "default_alpha_half")]
        alpha: f64,
        #[serde(default = "default_epsilon")]
        epsilon: f64,
        #[serde(default = "default_max_iter")]
        max_iter: usize,
        #[serde(default = "default_tolerance")]
        tolerance: f64,
        #[serde(default = "default_16")]
        max_witnesses: usize,
    },
}

fn default_alpha_half() -> f64 {
    0.5
}
fn default_epsilon() -> f64 {
    0.1
}
fn default_max_iter() -> usize {
    500
}
fn default_tolerance() -> f64 {
    1e-6
}
fn default_16() -> usize {
    16
}

pub(crate) fn run_curvature(raw: &str, _compact: bool) -> Result<PrimitiveEnvelope, CliError> {
    let req: CurvatureRequest = parse_input("curvature", raw)?;
    match req {
        CurvatureRequest::Forman { input } => {
            let report = forman_ricci_curvature(&input)
                .map_err(|e| domain_error("curvature", e.to_string()))?;
            let result = to_json_value("curvature", &report)?;
            let msg = format!(
                "Forman-Ricci curvature computed across {} edge(s).",
                report.edge_curvatures.len()
            );
            Ok(PrimitiveEnvelope::new(
                "curvature",
                "forman",
                "consistent",
                "exact",
                msg,
                result,
            ))
        }
        CurvatureRequest::Ollivier {
            space,
            relation_types,
            alpha,
            epsilon,
            max_iter,
            tolerance,
            max_witnesses,
        } => {
            let built = build_in_memory_space("curvature", &space)?;
            let input = OllivierRicciInput {
                space_id: built.space_id,
                relation_types,
                alpha,
                epsilon,
                max_iter,
                tolerance,
                max_witnesses,
            };
            let report = ollivier_ricci_curvature(&built.store, &input)
                .map_err(|e| domain_error("curvature", e.to_string()))?;
            let result = to_json_value("curvature", &report)?;
            let msg = format!(
                "Ollivier-Ricci curvature computed across {} edge(s).",
                report.edge_curvatures.len()
            );
            Ok(PrimitiveEnvelope::new(
                "curvature",
                "ollivier",
                "consistent",
                "bounded",
                msg,
                result,
            ))
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
enum TransportRequest {
    Sinkhorn {
        source: Vec<f64>,
        target: Vec<f64>,
        cost_matrix: Vec<Vec<f64>>,
        #[serde(default = "default_epsilon")]
        epsilon: f64,
        #[serde(default = "default_max_iter")]
        max_iter: usize,
        #[serde(default = "default_tolerance")]
        tolerance: f64,
    },
    Wasserstein {
        space: SpaceSpec,
        source_weights: BTreeMap<Id, f64>,
        target_weights: BTreeMap<Id, f64>,
        #[serde(default)]
        direction: Option<TraversalDirection>,
        #[serde(default)]
        relation_types: Vec<String>,
        #[serde(default = "default_alpha_half")]
        epsilon: f64,
        #[serde(default = "default_max_iter")]
        max_iter: usize,
        #[serde(default = "default_tolerance")]
        tolerance: f64,
    },
}

pub(crate) fn run_transport(raw: &str, compact: bool) -> Result<PrimitiveEnvelope, CliError> {
    let req: TransportRequest = parse_input("transport", raw)?;
    match req {
        TransportRequest::Sinkhorn {
            source,
            target,
            cost_matrix,
            epsilon,
            max_iter,
            tolerance,
        } => run_sinkhorn(
            &source,
            &target,
            &cost_matrix,
            epsilon,
            max_iter,
            tolerance,
            compact,
        ),
        TransportRequest::Wasserstein {
            space,
            source_weights,
            target_weights,
            direction,
            relation_types,
            epsilon,
            max_iter,
            tolerance,
        } => run_wasserstein(
            &space,
            source_weights,
            target_weights,
            direction,
            relation_types,
            epsilon,
            max_iter,
            tolerance,
            compact,
        ),
    }
}

fn run_sinkhorn(
    source: &[f64],
    target: &[f64],
    cost_matrix: &[Vec<f64>],
    epsilon: f64,
    max_iter: usize,
    tolerance: f64,
    compact: bool,
) -> Result<PrimitiveEnvelope, CliError> {
    let report = sinkhorn_transport(source, target, cost_matrix, epsilon, max_iter, tolerance)
        .map_err(|e| domain_error("transport", e.to_string()))?;
    let determinism = if report.converged { "exact" } else { "bounded" };
    let mut result = to_json_value("transport", &report)?;
    let mut omitted = Vec::new();
    if compact && strip_object_field(&mut result, "coupling") {
        omitted.push("result.coupling");
    }
    let msg = format!(
        "Sinkhorn transport cost={:.6}, converged={}.",
        report.transport_cost, report.converged
    );
    Ok(PrimitiveEnvelope::new(
        "transport",
        "sinkhorn",
        "consistent",
        determinism,
        msg,
        result,
    )
    .with_information_loss(omitted))
}

#[allow(clippy::too_many_arguments)]
fn run_wasserstein(
    space: &SpaceSpec,
    source_weights: BTreeMap<Id, f64>,
    target_weights: BTreeMap<Id, f64>,
    direction: Option<TraversalDirection>,
    relation_types: Vec<String>,
    epsilon: f64,
    max_iter: usize,
    tolerance: f64,
    compact: bool,
) -> Result<PrimitiveEnvelope, CliError> {
    let built = build_in_memory_space("transport", space)?;
    let input = SpaceWassersteinInput {
        space_id: built.space_id,
        source_weights,
        target_weights,
        direction: direction.unwrap_or(TraversalDirection::Both),
        relation_types,
        epsilon,
        max_iter,
        tolerance,
    };
    let report = space_wasserstein_distance(&built.store, &input)
        .map_err(|e| domain_error("transport", e.to_string()))?;
    let determinism = if report.transport.converged {
        "exact"
    } else {
        "bounded"
    };
    let mut result = to_json_value("transport", &report)?;
    let mut omitted = Vec::new();
    if compact {
        if let Some(t) = result.get_mut("transport") {
            if strip_object_field(t, "coupling") {
                omitted.push("result.transport.coupling");
            }
        }
    }
    let msg = format!(
        "Space Wasserstein distance={:.6}, converged={}.",
        report.distance, report.transport.converged
    );
    Ok(PrimitiveEnvelope::new(
        "transport",
        "wasserstein",
        "consistent",
        determinism,
        msg,
        result,
    )
    .with_information_loss(omitted))
}

#[derive(Debug, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
enum SheafRequest {
    Cohomology { sheaf: CellularSheaf },
    Typed { input: EffectLayerSheafInput },
    Diffusion { input: SheafDiffusionInput },
}

pub(crate) fn run_sheaf(raw: &str, compact: bool) -> Result<PrimitiveEnvelope, CliError> {
    let req: SheafRequest = parse_input("sheaf", raw)?;
    match req {
        SheafRequest::Cohomology { sheaf } => run_sheaf_cohomology(&sheaf, compact),
        SheafRequest::Typed { input } => run_sheaf_typed(&input),
        SheafRequest::Diffusion { input } => run_sheaf_diffusion(&input),
    }
}

fn run_sheaf_cohomology(
    sheaf: &CellularSheaf,
    compact: bool,
) -> Result<PrimitiveEnvelope, CliError> {
    let report =
        analyze_sheaf_cohomology(sheaf).map_err(|e| domain_error("sheaf", e.to_string()))?;
    let obs = to_value_vec("sheaf", &report.obstructions)?;
    let mut result = to_json_value("sheaf", &report)?;
    strip_object_field(&mut result, "obstructions");
    let mut omitted = Vec::new();
    if compact && strip_object_field(&mut result, "h0_basis") {
        omitted.push("result.h0_basis");
    }
    let status = if report.h1_dimension > 0 {
        "obstructed"
    } else {
        "consistent"
    };
    let msg = format!(
        "Sheaf cohomology: H0={}, H1={}, frustrated_cycles={}.",
        report.h0_dimension,
        report.h1_dimension,
        report.minimal_frustrated_cycles.len()
    );
    Ok(
        PrimitiveEnvelope::new("sheaf", "cohomology", status, "exact", msg, result)
            .with_obstructions(obs)
            .with_information_loss(omitted),
    )
}

fn run_sheaf_typed(input: &EffectLayerSheafInput) -> Result<PrimitiveEnvelope, CliError> {
    let report =
        analyze_typed_effect_sheaf(input).map_err(|e| domain_error("sheaf", e.to_string()))?;
    let result = to_json_value("sheaf", &report)?;
    let status = if report.violations.is_empty() && report.lock_order_cycles.is_empty() {
        "consistent"
    } else {
        "obstructed"
    };
    let obs: Vec<_> = report
        .violations
        .iter()
        .map(|v| to_json_value("sheaf", v))
        .collect::<Result<Vec<_>, _>>()?;
    let msg = format!(
        "Typed sheaf: H0={}, H1={}, violations={}, lock_cycles={}.",
        report.h0_dimension,
        report.h1_dimension,
        report.violations.len(),
        report.lock_order_cycles.len()
    );
    Ok(
        PrimitiveEnvelope::new("sheaf", "typed", status, "exact", msg, result)
            .with_obstructions(obs),
    )
}

fn run_sheaf_diffusion(input: &SheafDiffusionInput) -> Result<PrimitiveEnvelope, CliError> {
    let report = solve_sheaf_diffusion(input).map_err(|e| domain_error("sheaf", e.to_string()))?;
    let obs = to_value_vec("sheaf", &report.obstructions)?;
    let mut result = to_json_value("sheaf", &report)?;
    strip_object_field(&mut result, "obstructions");
    let determinism = if report.status == SheafSolveStatus::Converged {
        "exact"
    } else {
        "bounded"
    };
    let status = if obs.is_empty() {
        "consistent"
    } else {
        "obstructed"
    };
    let msg = format!(
        "Sheaf diffusion status={:?}, dirichlet_energy={:.6}.",
        report.status, report.dirichlet_energy
    );
    Ok(
        PrimitiveEnvelope::new("sheaf", "diffusion", status, determinism, msg, result)
            .with_obstructions(obs),
    )
}
