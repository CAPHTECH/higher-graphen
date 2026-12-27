//! Mode-keyed `output_schema` definitions for core NL and Geometry/Topology primitives.
//!
//! Each entry mirrors the actual `envelope.result` JSON shape AFTER top-level
//! `obstructions` / `unreviewed_candidates` deduplication stripping.

use serde_json::{json, Value};

pub(crate) fn output_schema_for(name: &str) -> Option<Value> {
    output_core(name)
        .or_else(|| output_geo(name))
        .or_else(|| super::schemas_output_more::output_schema_more(name))
}

fn output_core(name: &str) -> Option<Value> {
    match name {
        "sat" => Some(out_sat()),
        "argumentation" => Some(out_argumentation()),
        "ontology" => Some(out_ontology()),
        "deontic" => Some(out_deontic()),
        "constraint" => Some(out_constraint()),
        "voi" => Some(out_voi()),
        _ => None,
    }
}

fn output_geo(name: &str) -> Option<Value> {
    match name {
        "topology" => Some(out_topology()),
        "dowker" => Some(out_dowker()),
        "curvature" => Some(out_curvature()),
        "transport" => Some(out_transport()),
        "sheaf" => Some(out_sheaf()),
        "spectral" => Some(out_spectral()),
        "gluing" => Some(out_gluing()),
        _ => None,
    }
}

fn out_sat() -> Value {
    json!({
        "mode=analyze": {
            "sat": { "verdict": "SatVerdict", "conflicts": "usize", "decisions": "usize" },
            "mus": "optional (UNSAT only): { clause_ids: [Id] } | null",
            "mcs": "optional (UNSAT only): { satisfiable: bool, truncated: bool }"
        },
        "mode=solve": {
            "verdict": "SatVerdict",
            "conflicts": "usize",
            "decisions": "usize"
        },
        "mode=mus": {
            "clause_ids": "array<Id> (or result is null when no MUS)"
        },
        "mode=mcs": {
            "satisfiable": "bool",
            "truncated": "bool"
        }
    })
}

fn out_argumentation() -> Value {
    json!({
        "mode=framework": {
            "grounded_extension": "array<Id>",
            "defeats": "map<Id, array<Id>>",
            "admissible_extensions": "array<array<Id>> (omitted in --compact when empty)",
            "complete_extensions": "array<array<Id>> (omitted in --compact when empty)",
            "preferred_extensions": "array<array<Id>> (omitted in --compact when empty)",
            "stable_extensions": "array<array<Id>> (omitted in --compact when empty)",
            "acceptance": "map<Id, AcceptanceStatus>",
            "witnesses": "map<Id, AttackDefenseWitness>",
            "truncated": "bool"
        },
        "mode=defeasible": {
            "atom_tags": "map<Id, ProofTag>",
            "provable_positive": "array<Id>",
            "provable_negative": "array<Id>",
            "ambiguous_atoms": "array<Id>",
            "overridden_rules": "array<Id>"
        },
        "mode=compare": {
            "left_atom_tags": "map<Id, ProofTag> (omitted in --compact when empty)",
            "right_atom_tags": "map<Id, ProofTag> (omitted in --compact when empty)",
            "divergent_atoms": "array<{ atom: Id, left_tag?: ProofTag, right_tag?: ProofTag }> (omitted in --compact when empty)"
        }
    })
}

fn out_ontology() -> Value {
    json!({
        "mode=classify": {
            "subsumptions": "map<Id, array<Id>> (omitted in --compact)",
            "individual_types": "map<Id, array<Id>> (omitted in --compact)",
            "unsatisfiable_concepts": "map<Id, JustificationWitness | null>",
            "abox_inconsistencies": "array<ABoxConflict>",
            "steps_executed": "usize",
            "truncated": "bool"
        }
    })
}

fn out_deontic() -> Value {
    json!({
        "mode=check": {
            "active_norm_ids": "array<Id>",
            "superseded_norm_ids": "array<Id>",
            "superseded_reasons": "optional map<Id, { winner_norm_id: Id, reason: 'higher_entrenchment' | 'newer_version' }> (omitted when empty)",
            "conflicts": "array<NormConflict>"
        },
        "mode=revise": {
            "resulting_base": "BeliefBase",
            "retracted_ids": "array<Id>",
            "superseded_ids": "array<Id>",
            "polarity_index": "map<Id, array<bool>>"
        }
    })
}

fn out_constraint() -> Value {
    json!({
        "mode=difference": {
            "satisfiable": "bool",
            "assignment": "optional map<Id, i64>",
            "negative_cycle": "optional NegativeCycleWitness"
        },
        "mode=interval": {
            "consistent": "bool",
            "domains": "map<Id, IntervalDomain>",
            "wiped_out_vars": "array<Id>"
        },
        "mode=allen": {
            "path_consistent": "bool",
            "conflict_witness": "AllenConflictWitness | null",
            "tightened": "map<string, array<AllenBase>> (omitted in --compact)"
        }
    })
}

fn out_voi() -> Value {
    json!({
        "mode=multi_claim": {
            "claim_reports": "array<InformationGainReport> (omitted in --compact)",
            "aggregate_action_scores": "optional array<MultiClaimObservationScore>",
            "recommended_action_ids": "optional array<Id>"
        }
    })
}

fn out_topology() -> Value {
    json!({
        "mode=complex": {
            "complex_id": "Id",
            "vertex_count": "usize",
            "graph_edge_count": "usize",
            "component_count": "usize",
            "connected_components": "array<ConnectedComponentSummary>",
            "homology": "HomologySummary",
            "first_betti_number": "usize",
            "simple_hole_count": "usize",
            "has_simple_cycle": "bool",
            "simple_cycles": "optional array<SimpleCycleIndicator>",
            "findings": "optional array<TopologyFinding>"
        },
        "mode=distance": {
            "stage_count": "usize",
            "wasserstein_order": "u32",
            "dimensions": "array<PersistenceDimensionDistance> (matches omitted in --compact)",
            "max_bottleneck_doubled": "u64",
            "review_status": "ReviewStatus"
        }
    })
}

fn out_dowker() -> Value {
    json!({
        "mode=homology": {
            "vertex_count": "usize",
            "edge_count": "usize",
            "triangle_count": "usize",
            "betti_0": "usize",
            "betti_1": "usize",
            "betti_2": "usize",
            "euler_characteristic": "i64",
            "leaky_cycle_witnesses": "optional array<array<Id>>",
            "truncated": "bool"
        }
    })
}

fn out_curvature() -> Value {
    json!({
        "mode=forman": {
            "edge_curvatures": "map<Id, f64>",
            "vertex_curvatures": "map<Id, f64>",
            "mean_curvature": "f64",
            "min_curvature": "f64",
            "max_curvature": "f64",
            "negative_bottlenecks": "optional array<CurvatureEdgeWitness>",
            "positive_cores": "optional array<CurvatureEdgeWitness>"
        },
        "mode=ollivier": {
            "space_id": "Id",
            "alpha": "f64",
            "epsilon": "f64",
            "edge_curvatures": "map<Id, f64>",
            "vertex_curvatures": "map<Id, f64>",
            "mean_curvature": "f64",
            "min_curvature": "f64",
            "max_curvature": "f64",
            "max_marginal_error": "f64",
            "all_converged": "bool",
            "negative_bottlenecks": "optional array<CurvatureEdgeWitness>",
            "positive_cores": "optional array<CurvatureEdgeWitness>"
        }
    })
}

fn out_transport() -> Value {
    json!({
        "mode=sinkhorn": {
            "coupling": "array<array<f64>> (omitted in --compact)",
            "transport_cost": "f64",
            "marginal_error": "f64",
            "iterations": "usize",
            "converged": "bool",
            "dual_u": "array<f64>",
            "dual_v": "array<f64>"
        },
        "mode=wasserstein": {
            "space_id": "Id",
            "source_cells": "array<Id>",
            "target_cells": "array<Id>",
            "cost_matrix": "array<array<f64>>",
            "transport": "SinkhornTransportReport (coupling omitted in --compact)",
            "distance": "f64"
        }
    })
}

fn out_sheaf() -> Value {
    json!({
        "mode=cohomology": {
            "h0_dimension": "usize",
            "h1_dimension": "usize",
            "h0_basis": "optional array<map<Id, array<u8>>> (omitted in --compact)",
            "inconsistent_edge_witnesses": "optional array<Id>",
            "minimal_frustrated_cycles": "optional array<array<Id>>"
        },
        "mode=typed": {
            "h0_dimension": "usize",
            "h1_dimension": "usize",
            "violations": "optional array<TypedSheafViolation>",
            "lock_order_cycles": "optional array<array<Id>>",
            "obstructions": "optional array<Obstruction>"
        },
        "mode=diffusion": {
            "stalk_values": "map<Id, array<f64>>",
            "dirichlet_energy": "f64",
            "edge_disagreements": "optional array<EdgeDisagreementWitness>",
            "solver": "SheafSolverKind",
            "status": "SheafSolveStatus",
            "converged": "bool",
            "iterations_used": "usize",
            "residual_norm": "f64",
            "relative_residual_norm": "f64",
            "effective_step_size": "optional f64",
            "has_pins": "bool",
            "certified_energy_lower_bound": "optional f64"
        }
    })
}

fn out_spectral() -> Value {
    json!({
        "mode=hodge": {
            "gradient_flow": "array<f64> (omitted in --compact)",
            "curl_flow": "array<f64> (omitted in --compact)",
            "harmonic_flow": "array<f64> (omitted in --compact)",
            "gradient_energy": "f64",
            "curl_energy": "f64",
            "harmonic_energy": "f64",
            "gradient_ratio": "f64",
            "curl_ratio": "f64",
            "harmonic_ratio": "f64",
            "top_curl_edges": "optional array<CurlEdgeWitness>",
            "iterations_used": "usize",
            "residual": "f64"
        },
        "mode=ppr": {
            "scores": "optional array<CellScore>",
            "residual_mass": "f64",
            "pushes_used": "usize",
            "truncated": "bool"
        },
        "mode=resistance": {
            "pair_resistances": "optional array<ResistancePair>",
            "node_count": "usize",
            "edge_count": "usize",
            "iterations_used": "usize",
            "max_residual": "f64",
            "truncated": "bool"
        }
    })
}

fn out_gluing() -> Value {
    json!({
        "mode=check": {
            "id": "Id",
            "participants": "optional array<ParticipantRef>",
            "overlap_witnesses": "optional array<Id>",
            "difference_witnesses": "optional array<Id>",
            "context": "Id",
            "invariant_checks": "optional array<InvariantCheckResult>",
            "preservation_report": "optional PreservationReport",
            "result": "GluingResult",
            "evidence": "optional array<Id>",
            "confidence": "Confidence",
            "status": "ReviewStatus",
            "override_review": "optional ReviewRequirement"
        },
        "mode=detect": {
            "candidate_count": "usize"
        }
    })
}
