//! Handlers for Verification & Dynamics primitives (#31):
//! `petri`, `game`, `abstract_interpretation`, `model_checking`.

use super::{
    domain_error, parse_input, space_input::build_in_memory_space, space_input::SpaceSpec,
    strip_object_field, to_json_value, to_value_vec, PrimitiveEnvelope,
};
use crate::cli_error::CliError;
use higher_graphen_core::{Confidence, Id, Provenance, ReviewStatus, SourceKind, SourceRef};
use higher_graphen_reasoning::{
    abstract_interpretation::{run_fixpoint, AbstractGraph, FixpointOptions},
    game::{analyze_game, analyze_game_with_config, GameAnalysisConfig, NormalFormGame},
    model_checking::{check_model, ModelCheckingOptions, ModelCheckingQuery},
    petri::{
        analyze_coverability, compute_p_invariant_basis, compute_t_invariant_basis,
        coverability_report_to_obstructions, CoverabilityOptions, PetriNet,
        PetriObstructionContext,
    },
};
use serde::Deserialize;
use serde_json::json;

#[derive(Debug, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
enum PetriRequest {
    Coverability {
        net: PetriNet,
        #[serde(default)]
        options: Option<CoverabilityOptions>,
    },
    Invariants {
        net: PetriNet,
    },
}

pub(crate) fn run_petri(raw: &str, compact: bool) -> Result<PrimitiveEnvelope, CliError> {
    let req: PetriRequest = parse_input("petri", raw)?;
    match req {
        PetriRequest::Coverability { net, options } => {
            let opts = options.unwrap_or_default();
            let report = analyze_coverability(&net, &opts)
                .map_err(|e| domain_error("petri", e.to_string()))?;
            let space_id =
                Id::new("space:petri").map_err(|e| domain_error("petri", e.to_string()))?;
            let prov = Provenance::new(
                SourceRef::new(
                    SourceKind::custom("petri_coverability")
                        .map_err(|e| domain_error("petri", e.to_string()))?,
                ),
                Confidence::ONE,
            )
            .with_review_status(ReviewStatus::Unreviewed);
            let ctx = PetriObstructionContext::new(space_id, "petri_coverability", prov)
                .map_err(|e| domain_error("petri", e.to_string()))?;
            let obs_structs = coverability_report_to_obstructions(&net, &report, &ctx)
                .map_err(|e| domain_error("petri", e.to_string()))?;
            let obs = to_value_vec("petri", &obs_structs)?;
            let mut result = to_json_value("petri", &report)?;
            let mut omitted = Vec::new();
            if compact {
                for key in ["nodes", "edges"] {
                    if strip_object_field(&mut result, key) {
                        omitted.push(if key == "nodes" {
                            "result.nodes"
                        } else {
                            "result.edges"
                        });
                    }
                }
            }
            let status = if !obs.is_empty() {
                "obstructed"
            } else {
                "consistent"
            };
            let determinism = if report.truncated { "bounded" } else { "exact" };
            let msg = format!(
                "Petri coverability status={:?}, nodes={}, deadlocks={}, unbounded={}, truncated={}.",
                report.status,
                report.nodes.len(),
                report.deadlocks.len(),
                report.unbounded_places.len(),
                report.truncated
            );
            Ok(
                PrimitiveEnvelope::new("petri", "coverability", status, determinism, msg, result)
                    .with_obstructions(obs)
                    .with_information_loss(omitted),
            )
        }
        PetriRequest::Invariants { net } => {
            let p_inv = compute_p_invariant_basis(&net)
                .map_err(|e| domain_error("petri", e.to_string()))?;
            let t_inv = compute_t_invariant_basis(&net)
                .map_err(|e| domain_error("petri", e.to_string()))?;
            let msg = format!(
                "Petri invariants: {} P-invariant(s), {} T-invariant(s).",
                p_inv.len(),
                t_inv.len()
            );
            Ok(PrimitiveEnvelope::new(
                "petri",
                "invariants",
                "consistent",
                "exact",
                msg,
                json!({ "p_invariants": p_inv, "t_invariants": t_inv }),
            ))
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct GameRequest {
    game: NormalFormGame,
    #[serde(default)]
    config: Option<GameAnalysisConfig>,
}

pub(crate) fn run_game(raw: &str, compact: bool) -> Result<PrimitiveEnvelope, CliError> {
    let req: GameRequest = parse_input("game", raw)?;
    let report = match &req.config {
        Some(cfg) => analyze_game_with_config(&req.game, cfg),
        None => analyze_game(&req.game),
    }
    .map_err(|e| domain_error("game", e.to_string()))?;
    let obs = to_value_vec("game", &report.obstructions)?;
    let mut result = to_json_value("game", &report)?;
    strip_object_field(&mut result, "obstructions");
    let mut omitted = Vec::new();
    if compact {
        for key in ["potentials", "hodge"] {
            if strip_object_field(&mut result, key) {
                omitted.push(if key == "potentials" {
                    "result.potentials"
                } else {
                    "result.hodge"
                });
            }
        }
    }
    let status = if report.pure_nash_equilibria.is_empty() && !obs.is_empty() {
        "obstructed"
    } else {
        "consistent"
    };
    let determinism = if report.hodge_converged {
        "exact"
    } else {
        "bounded"
    };
    let msg = format!(
        "Game Hodge: potential_closeness={:.4}, pure_nash={}, cycles={}.",
        report.potential_closeness,
        report.pure_nash_equilibria.len(),
        report.best_response_cycles.len()
    );
    Ok(
        PrimitiveEnvelope::new("game", "hodge", status, determinism, msg, result)
            .with_obstructions(obs)
            .with_information_loss(omitted),
    )
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct AbsIntRequest {
    graph: AbstractGraph,
    #[serde(default)]
    options: Option<FixpointOptions>,
}

pub(crate) fn run_abstract_interpretation(
    raw: &str,
    compact: bool,
) -> Result<PrimitiveEnvelope, CliError> {
    let req: AbsIntRequest = parse_input("abstract_interpretation", raw)?;
    let opts = req.options.unwrap_or_default();
    let analysis_id = Id::new("absint:cli")
        .map_err(|e| domain_error("abstract_interpretation", e.to_string()))?;
    let report = run_fixpoint(analysis_id, &req.graph, &opts, &[])
        .map_err(|e| domain_error("abstract_interpretation", e.to_string()))?;
    let obs = to_value_vec("abstract_interpretation", &report.obstructions)?;
    let mut result = to_json_value("abstract_interpretation", &report)?;
    strip_object_field(&mut result, "obstructions");
    let mut omitted = Vec::new();
    if compact && strip_object_field(&mut result, "widening_events") {
        omitted.push("result.widening_events");
    }
    let status = if obs.is_empty() {
        "consistent"
    } else {
        "obstructed"
    };
    let determinism = if report.reached_fixpoint {
        "exact"
    } else {
        "bounded"
    };
    let msg = format!(
        "Abstract interpretation: reached_fixpoint={}, iterations={}, widening_events={}, obstructions={}.",
        report.reached_fixpoint,
        report.iterations,
        report.widening_events.len(),
        obs.len()
    );
    Ok(PrimitiveEnvelope::new(
        "abstract_interpretation",
        "fixpoint",
        status,
        determinism,
        msg,
        result,
    )
    .with_obstructions(obs)
    .with_information_loss(omitted))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ModelCheckingRequest {
    space: SpaceSpec,
    initial_cell_ids: Vec<Id>,
    forbidden_cell_ids: Vec<Id>,
    #[serde(default)]
    options: Option<ModelCheckingOptions>,
}

pub(crate) fn run_model_checking(raw: &str, _compact: bool) -> Result<PrimitiveEnvelope, CliError> {
    let req: ModelCheckingRequest = parse_input("model_checking", raw)?;
    let built = build_in_memory_space("model_checking", &req.space)?;
    let query =
        ModelCheckingQuery::new(built.space_id, req.initial_cell_ids, req.forbidden_cell_ids)
            .with_options(req.options.unwrap_or_default());
    let report = check_model(&query, &built.store)
        .map_err(|e| domain_error("model_checking", e.to_string()))?;
    let (status, determinism) = if report.is_unsafe() {
        ("obstructed", "exact")
    } else if report.is_unknown() {
        ("unknown", "bounded")
    } else {
        ("consistent", "exact")
    };
    let obs: Vec<_> = report
        .witness
        .iter()
        .map(|w| to_json_value("model_checking", w))
        .collect::<Result<Vec<_>, _>>()?;
    let result = to_json_value("model_checking", &report)?;
    let msg = format!(
        "Model checking: safe={}, unsafe={}, unknown={}, has_witness={}.",
        report.is_safe(),
        report.is_unsafe(),
        report.is_unknown(),
        report.witness.is_some()
    );
    Ok(PrimitiveEnvelope::new(
        "model_checking",
        "reachability",
        status,
        determinism,
        msg,
        result,
    )
    .with_obstructions(obs))
}
