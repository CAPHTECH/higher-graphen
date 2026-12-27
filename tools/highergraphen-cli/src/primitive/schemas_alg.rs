//! LLM-friendly schemas and runnable examples for Algebra & Incremental primitives (#30).

use serde_json::{json, Value};

pub(crate) fn schema_for_alg(name: &str) -> Option<Value> {
    match name {
        "semiring" => Some(schema_semiring()),
        "tropical" => Some(schema_tropical()),
        "order" => Some(schema_order()),
        "fca" => Some(schema_fca()),
        "egraph" => Some(schema_egraph()),
        "dbsp" => Some(schema_dbsp()),
        _ => None,
    }
}

fn schema_semiring() -> Value {
    json!({
        "primitive": "semiring",
        "description": "Closed-semiring algebraic path solver (tropical_min, confidence, why_provenance) over SpaceSpec.",
        "modes": ["tropical_min", "confidence", "why_provenance"],
        "notes": ["Pass --compact to omit result.values."],
        "input_schema": {
            "mode": "optional: 'tropical_min' (default) | 'confidence' | 'why_provenance'",
            "space": "SpaceSpec",
            "seed_cell_ids": ["Id"],
            "direction": "optional: 'outgoing' | 'incoming' | 'both'",
            "max_depth": "optional usize (default 8)",
            "max_cells": "optional usize (default 256)"
        },
        "example_input": {
            "mode": "tropical_min",
            "space": {
                "nodes": ["a", "b", "c"],
                "edges": [
                    { "id": "e1", "from": "a", "to": "b", "weight": 2.0 },
                    { "id": "e2", "from": "b", "to": "c", "weight": 3.0 }
                ]
            },
            "seed_cell_ids": ["a"]
        }
    })
}

fn schema_tropical() -> Value {
    json!({
        "primitive": "tropical",
        "description": "Exact rational Karp maximum cycle mean (throughput ceiling) and DAG critical path with sole-bottleneck sensitivity.",
        "modes": ["max_cycle_mean", "dag_critical_path"],
        "notes": ["Pass --compact in dag_critical_path mode to omit node_schedules and edge_schedules."],
        "input_schema": {
            "mode": "'max_cycle_mean' | 'dag_critical_path'",
            "graph": { "node_ids": ["Id"], "edges": [{ "id": "Id", "from": "Id", "to": "Id", "weight": "i64" }] }
        },
        "example_input": {
            "mode": "dag_critical_path",
            "graph": {
                "node_ids": ["start", "mid", "end"],
                "edges": [
                    { "id": "e1", "from": "start", "to": "mid", "weight": 5 },
                    { "id": "e2", "from": "mid", "to": "end", "weight": 7 }
                ]
            }
        }
    })
}

fn schema_order() -> Value {
    json!({
        "primitive": "order",
        "description": "Finite partial-order consistency, antisymmetry cycle detection, and lattice join/meet candidates.",
        "modes": ["analyze"],
        "input_schema": {
            "space_id": "optional Id",
            "relation_type": "optional string (default 'leq')",
            "pairs": [{ "id": "optional Id", "lower": "Id", "upper": "Id" }]
        },
        "example_input": {
            "pairs": [
                { "lower": "a", "upper": "b" },
                { "lower": "b", "upper": "c" }
            ]
        }
    })
}

fn schema_fca() -> Value {
    json!({
        "primitive": "fca",
        "description": "Formal Concept Analysis (Ganter NextClosure) computing concept lattices, Hasse edges, and equivalence groups.",
        "modes": ["lattice"],
        "notes": ["Pass --compact to omit result.concepts."],
        "input_schema": {
            "context": { "objects": ["Id"], "attributes": ["Id"], "incidences": { "obj_id": ["attr_id"] } },
            "max_concepts": "optional usize (default 256)"
        },
        "example_input": {
            "context": {
                "objects": ["o1", "o2"],
                "attributes": ["a1", "a2"],
                "incidences": { "o1": ["a1", "a2"], "o2": ["a1"] }
            }
        }
    })
}

fn schema_egraph() -> Value {
    json!({
        "primitive": "egraph",
        "description": "Deterministic Union-Find + congruence-closure e-graph quotient compression over structural signatures.",
        "modes": ["quotient"],
        "input_schema": {
            "signatures": { "cell_id": ["op_name", ["child_id"]] },
            "explicit_equivalences": [["cell_a", "cell_b"]]
        },
        "example_input": {
            "signatures": {
                "x": ["add", ["a", "b"]],
                "y": ["add", ["a", "b"]]
            },
            "explicit_equivalences": [["x", "y"]]
        }
    })
}

fn schema_dbsp() -> Value {
    json!({
        "primitive": "dbsp",
        "description": "Signed Z-set DBSP incremental relational equijoin and insertion/deletion-capable transitive closure.",
        "modes": ["transitive_closure", "equijoin"],
        "input_schema": {
            "mode=transitive_closure": { "mode": "transitive_closure", "max_depth": "optional usize (8)", "initial_edges": [["from", "to"]], "deltas": [{ "from": "Id", "to": "Id", "weight": "i64 (+1/-1)" }] },
            "mode=equijoin": { "mode": "equijoin", "left": [{ "key": "str", "value": "str", "weight": "i64" }], "right": [{ "key": "str", "value": "str", "weight": "i64" }] }
        },
        "example_input": {
            "mode": "transitive_closure",
            "max_depth": 4,
            "initial_edges": [["a", "b"], ["b", "c"]],
            "deltas": [{ "from": "b", "to": "c", "weight": -1 }]
        }
    })
}
