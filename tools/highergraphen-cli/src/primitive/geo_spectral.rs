//! Handlers for `spectral` (Hodge, PPR, effective resistance) and `gluing` primitives (#29).

use super::{
    domain_error, parse_input, space_input::build_in_memory_space, space_input::SpaceSpec,
    strip_object_field, to_json_value, to_value_vec, PrimitiveEnvelope,
};
use crate::cli_error::CliError;
use higher_graphen_core::{CorrespondenceCell, Id};
use higher_graphen_reasoning::{
    correspondence::{derive_correspondence_candidates, CorrespondenceDetectionInput},
    gluing::attempt_gluing,
};
use higher_graphen_structure::space::{
    spectral::{
        effective_resistance_in, hodge_decompose_1_chains, local_ppr_in, EffectiveResistanceInput,
        HodgeDecompositionInput, LocalPprInput,
    },
    traversal::TraversalDirection,
};
use serde::Deserialize;
use serde_json::json;

#[derive(Debug, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
enum SpectralRequest {
    Hodge {
        input: HodgeDecompositionInput,
    },
    Ppr {
        space: SpaceSpec,
        seed_cell_ids: Vec<Id>,
        #[serde(default)]
        direction: Option<TraversalDirection>,
        #[serde(default)]
        relation_types: Vec<String>,
        #[serde(default = "default_ppr_alpha")]
        alpha: f64,
        #[serde(default = "default_ppr_eps")]
        epsilon: f64,
        #[serde(default = "default_ppr_pushes")]
        max_pushes: usize,
        #[serde(default)]
        max_results: Option<usize>,
    },
    Resistance {
        space: SpaceSpec,
        seed_cell_ids: Vec<Id>,
        target_cell_ids: Vec<Id>,
        #[serde(default)]
        relation_types: Vec<String>,
        #[serde(default = "default_160")]
        max_cells: usize,
        #[serde(default = "default_120")]
        max_iterations: usize,
        #[serde(default = "default_tolerance")]
        tolerance: f64,
    },
}

fn default_ppr_alpha() -> f64 {
    0.15
}
fn default_ppr_eps() -> f64 {
    1e-4
}
fn default_ppr_pushes() -> usize {
    10_000
}
fn default_160() -> usize {
    160
}
fn default_120() -> usize {
    120
}
fn default_tolerance() -> f64 {
    1e-6
}

pub(crate) fn run_spectral(raw: &str, compact: bool) -> Result<PrimitiveEnvelope, CliError> {
    let req: SpectralRequest = parse_input("spectral", raw)?;
    match req {
        SpectralRequest::Hodge { input } => run_spectral_hodge(&input, compact),
        SpectralRequest::Ppr {
            space,
            seed_cell_ids,
            direction,
            relation_types,
            alpha,
            epsilon,
            max_pushes,
            max_results,
        } => run_spectral_ppr(
            &space,
            seed_cell_ids,
            direction,
            relation_types,
            alpha,
            epsilon,
            max_pushes,
            max_results,
        ),
        SpectralRequest::Resistance {
            space,
            seed_cell_ids,
            target_cell_ids,
            relation_types,
            max_cells,
            max_iterations,
            tolerance,
        } => run_spectral_resistance(
            &space,
            seed_cell_ids,
            target_cell_ids,
            relation_types,
            max_cells,
            max_iterations,
            tolerance,
        ),
    }
}

fn run_spectral_hodge(
    input: &HodgeDecompositionInput,
    compact: bool,
) -> Result<PrimitiveEnvelope, CliError> {
    let report =
        hodge_decompose_1_chains(input).map_err(|e| domain_error("spectral", e.to_string()))?;
    let mut result = to_json_value("spectral", &report)?;
    let mut omitted = Vec::new();
    if compact {
        for key in ["gradient_flow", "curl_flow", "harmonic_flow"] {
            if strip_object_field(&mut result, key) {
                omitted.push(match key {
                    "gradient_flow" => "result.gradient_flow",
                    "curl_flow" => "result.curl_flow",
                    _ => "result.harmonic_flow",
                });
            }
        }
    }
    let msg = format!(
        "Hodge decomposition: grad_energy={:.4}, curl_energy={:.4}, harmonic_energy={:.4}.",
        report.gradient_energy, report.curl_energy, report.harmonic_energy
    );
    Ok(
        PrimitiveEnvelope::new("spectral", "hodge", "consistent", "bounded", msg, result)
            .with_information_loss(omitted),
    )
}

#[allow(clippy::too_many_arguments)]
fn run_spectral_ppr(
    space: &SpaceSpec,
    seed_cell_ids: Vec<Id>,
    direction: Option<TraversalDirection>,
    relation_types: Vec<String>,
    alpha: f64,
    epsilon: f64,
    max_pushes: usize,
    max_results: Option<usize>,
) -> Result<PrimitiveEnvelope, CliError> {
    let built = build_in_memory_space("spectral", space)?;
    let input = LocalPprInput {
        space_id: built.space_id,
        seed_cell_ids,
        relation_types,
        direction: direction.unwrap_or(TraversalDirection::Outgoing),
        alpha,
        epsilon,
        max_pushes,
        max_results,
    };
    let report =
        local_ppr_in(&built.store, &input).map_err(|e| domain_error("spectral", e.to_string()))?;
    let obs: Vec<_> = report
        .obstructions
        .iter()
        .map(|s| json!({ "reason": s }))
        .collect();
    let mut result = to_json_value("spectral", &report)?;
    strip_object_field(&mut result, "obstructions");
    let determinism = if report.truncated { "bounded" } else { "exact" };
    let msg = format!(
        "Local PPR scored {} cell(s), truncated={}.",
        report.scores.len(),
        report.truncated
    );
    Ok(
        PrimitiveEnvelope::new("spectral", "ppr", "consistent", determinism, msg, result)
            .with_obstructions(obs),
    )
}

#[allow(clippy::too_many_arguments)]
fn run_spectral_resistance(
    space: &SpaceSpec,
    seed_cell_ids: Vec<Id>,
    target_cell_ids: Vec<Id>,
    relation_types: Vec<String>,
    max_cells: usize,
    max_iterations: usize,
    tolerance: f64,
) -> Result<PrimitiveEnvelope, CliError> {
    let built = build_in_memory_space("spectral", space)?;
    let input = EffectiveResistanceInput {
        space_id: built.space_id,
        seed_cell_ids,
        target_cell_ids,
        relation_types,
        max_cells,
        max_iterations,
        tolerance,
    };
    let report = effective_resistance_in(&built.store, &input)
        .map_err(|e| domain_error("spectral", e.to_string()))?;
    let obs: Vec<_> = report
        .obstructions
        .iter()
        .map(|s| json!({ "reason": s }))
        .collect();
    let mut result = to_json_value("spectral", &report)?;
    strip_object_field(&mut result, "obstructions");
    let determinism = if report.truncated { "bounded" } else { "exact" };
    let msg = format!(
        "Effective resistance computed for {} pair(s), truncated={}.",
        report.pair_resistances.len(),
        report.truncated
    );
    Ok(PrimitiveEnvelope::new(
        "spectral",
        "resistance",
        "consistent",
        determinism,
        msg,
        result,
    )
    .with_obstructions(obs))
}

#[derive(Debug, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
enum GluingRequest {
    Check { cell: Box<CorrespondenceCell> },
    Detect { input: CorrespondenceDetectionInput },
}

pub(crate) fn run_gluing(raw: &str, _compact: bool) -> Result<PrimitiveEnvelope, CliError> {
    let req: GluingRequest = parse_input("gluing", raw)?;
    match req {
        GluingRequest::Check { cell } => {
            let attempt =
                attempt_gluing(&cell).map_err(|e| domain_error("gluing", e.to_string()))?;
            let result = to_json_value("gluing", &attempt)?;
            let is_success = matches!(
                attempt.result,
                higher_graphen_core::GluingResult::Success { .. }
            );
            let status = if is_success {
                "consistent"
            } else {
                "obstructed"
            };
            let msg = format!(
                "Gluing check result={:?}, status={:?}.",
                attempt.result, attempt.status
            );
            Ok(PrimitiveEnvelope::new(
                "gluing", "check", status, "exact", msg, result,
            ))
        }
        GluingRequest::Detect { input } => {
            let detection = derive_correspondence_candidates(input)
                .map_err(|e| domain_error("gluing", e.to_string()))?;
            let unreviewed = to_value_vec("gluing", &detection.candidates)?;
            let msg = format!(
                "Detected {} unreviewed correspondence candidate(s).",
                unreviewed.len()
            );
            Ok(PrimitiveEnvelope::new(
                "gluing",
                "detect",
                "consistent",
                "exact",
                msg,
                json!({ "candidate_count": unreviewed.len() }),
            )
            .with_unreviewed(unreviewed))
        }
    }
}
