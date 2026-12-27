//! LLM-friendly schemas and runnable examples for Verification & Graph primitives (#31).

use serde_json::{json, Value};

pub(crate) fn schema_for_ver(name: &str) -> Option<Value> {
    match name {
        "petri" => Some(schema_petri()),
        "game" => Some(schema_game()),
        "abstract_interpretation" => Some(schema_absint()),
        "model_checking" => Some(schema_model_checking()),
        "slicing" => Some(schema_slicing()),
        "graph_analytics" => Some(schema_graph_analytics()),
        _ => None,
    }
}

fn schema_petri() -> Value {
    json!({
        "primitive": "petri",
        "description": "Karp-Miller coverability analysis (deadlock/unbounded/starvation witnesses) and exact i128 P/T-invariant bases.",
        "modes": ["coverability", "invariants"],
        "input_schema": {
            "mode=coverability": { "mode": "coverability", "net": "PetriNet { id, places[], transitions[], pre{}, post{}, initial_marking{} }", "options": "optional CoverabilityOptions" },
            "mode=invariants": { "mode": "invariants", "net": "PetriNet" }
        },
        "example_input": {
            "mode": "coverability",
            "net": {
                "id": "demo_net",
                "places": [{ "id": "p1" }, { "id": "p2" }],
                "transitions": [{ "id": "t1" }],
                "pre": { "p1": { "t1": 1 } },
                "post": { "p2": { "t1": 1 } },
                "initial_marking": { "p1": 1, "p2": 0 }
            }
        }
    })
}

fn schema_game() -> Value {
    json!({
        "primitive": "game",
        "description": "N-player normal-form game lifted to a 2-complex with exact Kronecker Hodge decomposition, pure Nash equilibria, and best-response cycles.",
        "modes": ["hodge"],
        "notes": ["Pass --compact to omit result.potentials and result.hodge."],
        "input_schema": {
            "game": { "space_id": "Id", "player_ids": ["Id"], "strategy_labels": [["str"]], "payoffs": [["f64"]] },
            "config": "optional GameAnalysisConfig"
        },
        "example_input": {
            "game": {
                "space_id": "s_game",
                "player_ids": ["p1", "p2"],
                "strategy_labels": [["H", "T"], ["H", "T"]],
                "payoffs": [[1.0, -1.0], [-1.0, 1.0], [-1.0, 1.0], [1.0, -1.0]]
            }
        }
    })
}

fn schema_absint() -> Value {
    json!({
        "primitive": "abstract_interpretation",
        "description": "Conservative abstract-domain fixpoint iteration with widening events, soundness status, and concrete witness summaries.",
        "modes": ["fixpoint"],
        "input_schema": {
            "graph": { "domain": "'dependency_reachability' | 'context_membership' | 'region_membership'", "nodes": [{ "node_id": "Id", "successors": [] }], "seeds": [{ "node_id": "Id", "possible_concrete_ids": ["Id"], "definite_concrete_ids": ["Id"] }], "soundness": "'sound' | 'unknown' | 'unsound'" },
            "options": "optional FixpointOptions"
        },
        "example_input": {
            "graph": {
                "domain": "dependency_reachability",
                "nodes": [
                    { "node_id": "n1", "successors": [{ "target_node_id": "n2" }] },
                    { "node_id": "n2", "successors": [] }
                ],
                "seeds": [
                    { "node_id": "n1", "possible_concrete_ids": ["c1"], "definite_concrete_ids": ["c1"] }
                ],
                "soundness": "sound"
            }
        }
    })
}

fn schema_model_checking() -> Value {
    json!({
        "primitive": "model_checking",
        "description": "Bounded finite-state reachability checker for forbidden states over SpaceSpec.",
        "modes": ["reachability"],
        "input_schema": {
            "space": "SpaceSpec",
            "initial_cell_ids": ["Id"],
            "forbidden_cell_ids": ["Id"],
            "options": "optional ModelCheckingOptions"
        },
        "example_input": {
            "space": {
                "nodes": ["start", "mid", "bad"],
                "edges": [
                    { "id": "e1", "from": "start", "to": "mid" },
                    { "id": "e2", "from": "mid", "to": "bad" }
                ]
            },
            "initial_cell_ids": ["start"],
            "forbidden_cell_ids": ["bad"]
        }
    })
}

fn schema_slicing() -> Value {
    json!({
        "primitive": "slicing",
        "description": "Post-dominators, backward slicing, and noninterference checks over SpaceSpec.",
        "modes": ["post_dominators", "backward_slice", "noninterference"],
        "input_schema": {
            "mode=post_dominators": { "mode": "post_dominators", "space": "SpaceSpec", "root_cell_ids": ["Id"], "max_cells": "optional usize (256)" },
            "mode=backward_slice": { "mode": "backward_slice", "space": "SpaceSpec", "target_cell_ids": ["Id"], "max_cells": "optional usize (256)" },
            "mode=noninterference": { "mode": "noninterference", "space": "SpaceSpec", "high_sources": ["Id"], "low_sinks": ["Id"], "sanitizers": ["Id"] }
        },
        "example_input": {
            "mode": "noninterference",
            "space": {
                "nodes": ["secret", "pipe", "public"],
                "edges": [
                    { "id": "e1", "from": "secret", "to": "pipe" },
                    { "id": "e2", "from": "pipe", "to": "public" }
                ]
            },
            "high_sources": ["secret"],
            "low_sinks": ["public"],
            "sanitizers": []
        }
    })
}

fn schema_graph_analytics() -> Value {
    json!({
        "primitive": "graph_analytics",
        "description": "Graph analytics (components, centrality, dominators, bridges) and observational Unreviewed temporal co-change hypergraph coupling.",
        "modes": ["analyze", "cochange"],
        "input_schema": {
            "mode=analyze": { "mode": "analyze", "space": "SpaceSpec", "seed_cell_ids": "optional [Id]", "direction": "optional", "max_depth": "optional usize" },
            "mode=cochange": { "mode": "cochange", "input": { "commits": [{ "commit_id": "str", "member_ids": ["Id"] }], "static_edges": [["a", "b"]], "min_cochange_count": "usize", "max_pairs": "usize" } }
        },
        "example_input": {
            "mode": "cochange",
            "input": {
                "commits": [
                    { "commit_id": "c1", "member_ids": ["auth.rs", "billing.rs"] },
                    { "commit_id": "c2", "member_ids": ["auth.rs", "billing.rs"] }
                ],
                "min_cochange_count": 2,
                "max_pairs": 10
            }
        }
    })
}
