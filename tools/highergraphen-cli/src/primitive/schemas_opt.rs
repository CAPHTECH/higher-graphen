//! LLM-friendly schemas and runnable examples for Evidence, Info Theory & Optimization primitives (#32).

use serde_json::{json, Value};

pub(crate) fn schema_for_opt(name: &str) -> Option<Value> {
    match name {
        "causal" => Some(schema_causal()),
        "prover" => Some(schema_prover()),
        "optimization" => Some(schema_optimization()),
        "mdl" => Some(schema_mdl()),
        "projection" => Some(schema_projection()),
        _ => None,
    }
}

fn schema_causal() -> Value {
    json!({
        "primitive": "causal",
        "description": "Conservative causal graph assessment (correlation vs intervention, unadjusted confounders) and Bayesian likelihood confidence updates.",
        "modes": ["assess_pair", "assess_claim", "update_confidence"],
        "input_schema": {
            "mode=assess_pair": { "mode": "assess_pair", "graph": "CausalGraph", "cause_id": "Id", "effect_id": "Id" },
            "mode=assess_claim": { "mode": "assess_claim", "graph": "CausalGraph", "claim_id": "Id" },
            "mode=update_confidence": { "mode": "update_confidence", "input": "ConfidenceUpdateInput" }
        },
        "example_input": {
            "mode": "assess_pair",
            "cause_id": "coffee",
            "effect_id": "alertness",
            "graph": {
                "variables": [
                    { "id": "coffee", "name": "Coffee" },
                    { "id": "alertness", "name": "Alertness" }
                ],
                "observed_correlations": [
                    {
                        "id": "obs1",
                        "variable_a_id": "coffee",
                        "variable_b_id": "alertness",
                        "direction": "positive",
                        "magnitude": 0.6,
                        "provenance": {
                            "source": { "kind": "custom:survey", "source_local_id": "s1" },
                            "confidence": 0.8,
                            "review_status": "unreviewed"
                        }
                    }
                ]
            }
        }
    })
}

fn schema_prover() -> Value {
    json!({
        "primitive": "prover",
        "description": "Built-in bounded finite Boolean prover with explicit unknown/unsupported boundaries.",
        "modes": ["solve"],
        "input_schema": {
            "problem": { "id": "Id", "kind": { "kind": "'clauses'", "clauses": [{ "literals": [{ "proposition_id": "Id", "polarity": "bool" }] }] } },
            "limits": { "max_propositions": "usize", "max_assignments": "usize" }
        },
        "example_input": {
            "problem": {
                "id": "p1",
                "kind": {
                    "kind": "clauses",
                    "clauses": [
                        { "literals": [{ "proposition_id": "a", "polarity": true }] },
                        { "literals": [{ "proposition_id": "a", "polarity": false }] }
                    ]
                }
            }
        }
    })
}

fn schema_optimization() -> Value {
    json!({
        "primitive": "optimization",
        "description": "Multi-objective Pareto frontiers, minimum hitting sets, and lazy-greedy submodular knapsack maximization.",
        "modes": ["pareto", "hitting_set", "submodular"],
        "input_schema": {
            "mode=pareto": { "mode": "pareto", "problem": "OptimizationProblem" },
            "mode=hitting_set": { "mode": "hitting_set", "problem": "HittingSetProblem" },
            "mode=submodular": { "mode": "submodular", "problem": { "candidates": [{ "id": "Id", "covers": { "elem": "f64" }, "cost": "f64", "group": "optional str" }], "budget": "f64", "max_items": "optional usize", "group_caps": {} } }
        },
        "example_input": {
            "mode": "submodular",
            "problem": {
                "candidates": [
                    { "id": "s1", "covers": { "u1": 1.0, "u2": 1.0 }, "cost": 2.0 },
                    { "id": "s2", "covers": { "u2": 1.0, "u3": 1.0 }, "cost": 2.0 },
                    { "id": "s3", "covers": { "u3": 1.0 }, "cost": 3.0 }
                ],
                "budget": 4.0
            }
        }
    })
}

fn schema_mdl() -> Value {
    json!({
        "primitive": "mdl",
        "description": "Minimum Description Length (MDL) graph summarization (supernodes + correction edges).",
        "modes": ["summarize"],
        "input_schema": {
            "space": "SpaceSpec",
            "seed_cell_ids": ["Id"],
            "max_cells": "optional usize (128)",
            "max_supernodes": "optional usize (16)",
            "max_merges": "optional usize (64)"
        },
        "example_input": {
            "space": {
                "nodes": ["a", "b", "c", "d"],
                "edges": [
                    { "id": "e1", "from": "a", "to": "c" },
                    { "id": "e2", "from": "a", "to": "d" },
                    { "id": "e3", "from": "b", "to": "c" },
                    { "id": "e4", "from": "b", "to": "d" }
                ]
            },
            "seed_cell_ids": ["a"]
        }
    })
}

fn schema_projection() -> Value {
    json!({
        "primitive": "projection",
        "description": "Budgeted hierarchical projection over SpaceSpec with explicit information-loss accounting.",
        "modes": ["budgeted"],
        "notes": ["Pass --compact to omit result.entries."],
        "input_schema": {
            "space": "SpaceSpec",
            "seed_cell_ids": "optional [Id]",
            "item_budget": "usize",
            "direction": "optional: 'outgoing' | 'incoming' | 'both'",
            "max_depth": "optional usize"
        },
        "example_input": {
            "space": {
                "nodes": ["n1", "n2", "n3", "n4"],
                "edges": [
                    { "id": "e1", "from": "n1", "to": "n2" },
                    { "id": "e2", "from": "n2", "to": "n3" },
                    { "id": "e3", "from": "n3", "to": "n4" }
                ]
            },
            "seed_cell_ids": ["n1"],
            "item_budget": 2
        }
    })
}
