//! Mode-keyed `output_schema` definitions for Algebra, Verification, and Evidence/Opt primitives.
//!
//! Each entry mirrors the actual `envelope.result` JSON shape AFTER top-level
//! `obstructions` / `unreviewed_candidates` deduplication stripping.

use serde_json::{json, Value};

pub(crate) fn output_schema_more(name: &str) -> Option<Value> {
    output_alg(name)
        .or_else(|| output_ver(name))
        .or_else(|| output_opt(name))
}

fn output_alg(name: &str) -> Option<Value> {
    match name {
        "semiring" => Some(out_semiring()),
        "tropical" => Some(out_tropical()),
        "order" => Some(out_order()),
        "fca" => Some(out_fca()),
        "egraph" => Some(out_egraph()),
        "dbsp" => Some(out_dbsp()),
        _ => None,
    }
}

fn output_ver(name: &str) -> Option<Value> {
    match name {
        "petri" => Some(out_petri()),
        "game" => Some(out_game()),
        "abstract_interpretation" => Some(out_abs_int()),
        "model_checking" => Some(out_model_checking()),
        "slicing" => Some(out_slicing()),
        "graph_analytics" => Some(out_graph_analytics()),
        _ => None,
    }
}

fn output_opt(name: &str) -> Option<Value> {
    match name {
        "causal" => Some(out_causal()),
        "prover" => Some(out_prover()),
        "optimization" => Some(out_optimization()),
        "mdl" => Some(out_mdl()),
        "projection" => Some(out_projection()),
        _ => None,
    }
}

fn out_semiring() -> Value {
    json!({
        "mode=tropical_min": {
            "values": "optional map<Id, u64 | null> (omitted in --compact)",
            "iterations": "usize",
            "converged": "bool",
            "truncated": "bool",
            "obstructions": "optional array<string>"
        },
        "mode=confidence": {
            "values": "optional map<Id, u32> (fixed-point scale 1_000_000 = 1.0; omitted in --compact)",
            "iterations": "usize",
            "converged": "bool",
            "truncated": "bool",
            "obstructions": "optional array<string>"
        },
        "mode=why_provenance": {
            "values": "optional map<Id, { monomials?: array<array<Id>>, max_monomials: usize, truncated: bool }> (omitted in --compact)",
            "iterations": "usize",
            "converged": "bool",
            "truncated": "bool",
            "obstructions": "optional array<string>"
        }
    })
}

fn out_tropical() -> Value {
    json!({
        "mode=max_cycle_mean": {
            "lambda_max": "optional RationalMean",
            "lambda_max_f64": "optional f64",
            "has_cycle": "bool",
            "bottleneck_cycle": "optional CycleWitness",
            "component_results": "optional array<SccCycleMeanSummary>",
            "acyclic_node_ids": "optional array<Id>"
        },
        "mode=dag_critical_path": {
            "makespan": "i64",
            "topological_order": "optional array<Id>",
            "node_schedules": "optional map<Id, NodeSchedule> (omitted in --compact)",
            "edge_schedules": "optional map<Id, EdgeSchedule> (omitted in --compact)",
            "critical_node_ids": "optional array<Id>",
            "critical_edge_ids": "optional array<Id>",
            "sensitivity": "optional map<Id, BottleneckSensitivity>"
        }
    })
}

fn out_order() -> Value {
    json!({
        "mode=analyze": {
            "relation_set_id": "Id",
            "space_id": "Id",
            "relation_type": "string",
            "selected_relation_ids": "optional array<Id>",
            "status": "OrderCheckStatus",
            "cycle_witness": "optional array<Id>",
            "antisymmetry_violations": "optional array<AntisymmetryViolation>",
            "incomparable_pairs": "optional array<OrderPair> (omitted in --compact)",
            "least_upper_bound_candidates": "optional array<OrderBoundCandidates>",
            "greatest_lower_bound_candidates": "optional array<OrderBoundCandidates>"
        }
    })
}

fn out_fca() -> Value {
    json!({
        "mode=lattice": {
            "concepts": "optional array<FormalConcept> (omitted in --compact)",
            "hasse_edges": "optional array<[Id, Id]>",
            "object_equivalence_groups": "optional array<ConceptEquivalenceGroup>",
            "attribute_equivalence_groups": "optional array<ConceptEquivalenceGroup>",
            "truncated": "bool"
        }
    })
}

fn out_egraph() -> Value {
    json!({
        "mode=quotient": {
            "quotient_classes": "optional array<QuotientClass>",
            "canonical_map": "optional map<Id, Id>",
            "clone_groups": "optional array<array<Id>>",
            "original_cell_count": "usize",
            "quotient_cell_count": "usize",
            "collapsed_cell_count": "usize",
            "information_loss": "optional array<string>"
        }
    })
}

fn out_dbsp() -> Value {
    json!({
        "mode=transitive_closure": {
            "max_depth": "usize",
            "active_edges": "array<{ from: Id, to: Id, weight: i64 }>",
            "reachable": "array<{ from: Id, to: Id, count: usize }>",
            "changed_pairs": "array<{ from: Id, to: Id }>"
        },
        "mode=equijoin": {
            "rows": "array<{ key: string, left_value: string, right_value: string, weight: i64 }>"
        }
    })
}

fn out_petri() -> Value {
    json!({
        "mode=coverability": {
            "net_id": "Id",
            "status": "CoverabilityStatus",
            "truncated": "bool",
            "explored_nodes": "usize",
            "nodes": "array<CoverabilityNode> (omitted in --compact)",
            "edges": "array<CoverabilityEdge> (omitted in --compact)",
            "deadlocks": "optional array<DeadlockWitness>",
            "unbounded_places": "optional map<Id, UnboundedFinding>",
            "dead_transitions": "optional array<Id>",
            "starvation_findings": "optional array<StarvationFinding>",
            "forbidden_witnesses": "optional array<ForbiddenMarkingWitness>",
            "max_observed_tokens": "map<Id, ExtendedToken>"
        },
        "mode=invariants": {
            "p_invariants": "array<InvariantVector>",
            "t_invariants": "array<InvariantVector>"
        }
    })
}

fn out_game() -> Value {
    json!({
        "mode=hodge": {
            "space_id": "Id",
            "hodge": "HodgeDecompositionReport (omitted in --compact)",
            "total_flow_energy": "f64",
            "potential_closeness": "f64",
            "hodge_converged": "bool",
            "normalized_residual": "f64",
            "potentials": "map<Id, f64> (omitted in --compact)",
            "potential_maxima": "array<usize>",
            "local_potential_maxima": "array<usize>",
            "pure_nash_equilibria": "array<usize>",
            "pure_nash_profile_ids": "array<Id>",
            "best_response_cycles": "optional array<BestResponseCycle>"
        }
    })
}

fn out_abs_int() -> Value {
    json!({
        "mode=fixpoint": {
            "analysis_id": "Id",
            "node_states": "array<NodeAbstractState>",
            "reached_fixpoint": "bool",
            "iterations": "usize",
            "definitely_satisfied_check_ids": "optional array<Id>",
            "possibly_violated_check_ids": "optional array<Id>",
            "unknown_region_node_ids": "optional array<Id>",
            "widening_events": "optional array<WideningEvent> (omitted in --compact)",
            "information_loss": "optional array<string>"
        }
    })
}

fn out_model_checking() -> Value {
    json!({
        "mode=reachability": {
            "space_id": "Id",
            "initial_cell_ids": "array<Id>",
            "forbidden_cell_ids": "array<Id>",
            "status": "SafetyStatus",
            "exhaustive": "bool",
            "max_depth": "optional usize",
            "witness": "optional ForbiddenWitness",
            "visited_cell_ids": "optional array<Id>",
            "frontier_cell_ids": "optional array<Id>",
            "unreachable_forbidden_cell_ids": "optional array<Id>",
            "unknown_reason": "optional string"
        }
    })
}

fn out_slicing() -> Value {
    json!({
        "mode=post_dominators": {
            "exit_cell_ids": "optional array<Id>",
            "immediate_post_dominators": "optional map<Id, Id>",
            "control_dependence": "optional map<Id, array<Id>>",
            "truncated": "bool"
        },
        "mode=backward_slice": {
            "target_cell_ids": "array<Id>",
            "slice_cell_ids": "optional array<Id>",
            "control_dependent_cell_ids": "optional array<Id>",
            "data_dependent_cell_ids": "optional array<Id>",
            "truncated": "bool"
        },
        "mode=noninterference": {
            "status": "NoninterferenceStatus",
            "witness_paths": "optional array<array<Id>>",
            "sanitizer_cut_cells": "optional array<Id>",
            "truncated": "bool"
        }
    })
}

fn out_graph_analytics() -> Value {
    json!({
        "mode=analyze": {
            "space_id": "Id",
            "seed_cell_ids": "optional array<Id>",
            "impact_cone_cell_ids": "optional array<Id>",
            "articulation_cell_ids": "optional array<Id>",
            "bridge_incidence_ids": "optional array<Id>",
            "connected_components": "optional array<GraphAnalyticsComponent> (omitted in --compact)",
            "strongly_connected_components": "optional array<GraphAnalyticsComponent>",
            "centrality_scores": "optional array<GraphCentralityScore> (omitted in --compact)",
            "cut_cell_candidate_ids": "optional array<Id>",
            "dominator_candidates": "optional array<GraphDominatorCandidate>",
            "min_cut_cell_sets": "optional array<array<Id>>"
        },
        "mode=cochange": {
            "total_commits": "usize",
            "total_hyperedges": "usize",
            "static_confirmed_pairs": "usize",
            "caveat": "string",
            "truncated": "bool"
        }
    })
}

fn out_causal() -> Value {
    let assessment = json!({
        "claim_id": "optional Id",
        "cause_id": "Id",
        "effect_id": "Id",
        "status": "CausalAssessmentStatus",
        "observed_correlation_ids": "optional array<Id>",
        "supporting_intervention_ids": "optional array<Id>",
        "adjustment_set_ids": "optional array<Id>",
        "unadjusted_confounder_ids": "optional array<Id>",
        "contradicting_claim_ids": "optional array<Id>"
    });
    json!({
        "mode=assess_pair": assessment,
        "mode=assess_claim": assessment,
        "mode=update_confidence": {
            "claim_id": "Id",
            "prior": "Confidence",
            "supporting_evidence": "optional array<ConfidenceEvidence>",
            "contradicting_evidence": "optional array<ConfidenceEvidence>",
            "posterior": "Confidence",
            "review_status": "ReviewStatus"
        }
    })
}

fn out_prover() -> Value {
    json!({
        "mode=solve": {
            "problem_id": "Id",
            "status": "SolveStatus",
            "model": "Assignment | null",
            "obligation_results": "optional array<ObligationReport>",
            "unknown_reason": "string | null",
            "unsupported_reason": "string | null",
            "usage": "SolverUsage"
        }
    })
}

fn out_optimization() -> Value {
    json!({
        "mode=pareto": {
            "problem_id": "Id",
            "status": "OptimizationStatus",
            "selected_candidate_ids": "optional array<Id>",
            "ranked_candidate_ids": "optional array<Id>",
            "pareto_frontier": "optional array<Id>",
            "dominated_candidate_ids": "optional array<Id>",
            "violated_constraint_ids": "optional array<Id>",
            "obstructions": "optional array<string>",
            "review_status": "ReviewStatus"
        },
        "mode=hitting_set": {
            "selected_ids": "optional array<Id>",
            "total_cost": "u64",
            "exact": "bool",
            "nodes_expanded": "usize",
            "unhit_count": "usize"
        },
        "mode=submodular": {
            "selected_ids": "optional array<Id>",
            "total_gain": "f64",
            "total_cost": "f64",
            "marginal_gains": "optional array<f64>",
            "approximation_guarantee": "f64",
            "covered_weights": "optional map<Id, f64>",
            "uncovered_ids": "optional array<Id>",
            "obstructions": "optional array<string>"
        }
    })
}

fn out_mdl() -> Value {
    json!({
        "mode=summarize": {
            "supernodes": "optional array<MdlSupernode>",
            "super_edges": "optional array<MdlSuperEdge>",
            "positive_corrections": "optional array<MdlCorrectionEdge> (omitted in --compact)",
            "negative_corrections": "optional array<MdlCorrectionEdge> (omitted in --compact)",
            "bits_before": "f64",
            "bits_after": "f64",
            "compression_ratio": "f64",
            "exact_reconstruction": "bool",
            "dropped_correction_loss": "usize",
            "truncated": "bool"
        }
    })
}

fn out_projection() -> Value {
    json!({
        "mode=budgeted": {
            "space_id": "Id",
            "complex_id": "optional Id",
            "seed_cell_ids": "optional array<Id>",
            "item_budget": "usize",
            "eligible_cell_count": "usize",
            "entries": "optional array<BudgetedProjectionEntry> (omitted in --compact)",
            "included_cell_ids": "optional array<Id>",
            "omitted_cell_ids": "optional array<Id>",
            "omitted_count": "usize",
            "coverage_ratio": "f64",
            "truncated": "bool",
            "information_loss": "optional array<InformationLoss>",
            "loss_report": "ProjectionLossReport"
        }
    })
}
