//! LLM-friendly schemas and runnable examples for Geometry & Topology primitives (#29).

use serde_json::{json, Value};

pub(crate) fn schema_for_geo(name: &str) -> Option<Value> {
    match name {
        "topology" => Some(schema_topology()),
        "dowker" => Some(schema_dowker()),
        "curvature" => Some(schema_curvature()),
        "transport" => Some(schema_transport()),
        "sheaf" => Some(schema_sheaf()),
        "spectral" => Some(schema_spectral()),
        "gluing" => Some(schema_gluing()),
        _ => None,
    }
}

fn schema_topology() -> Value {
    json!({
        "primitive": "topology",
        "description": "Z2 cell-complex homology (Betti numbers, Euler characteristic) and exact bottleneck/Wasserstein persistence diagram distances.",
        "modes": ["complex", "distance"],
        "input_schema": {
            "mode=complex": { "mode": "complex", "space": "SpaceSpec { space_id?, nodes[], edges[{id?,from,to,relation?,directed?,weight?}], faces[{id,boundary_edges[]}] }" },
            "mode=distance": { "mode": "distance", "request": { "stage_ids": ["Id"], "left": ["PersistenceInterval"], "right": ["PersistenceInterval"], "wasserstein_order": "u32", "drift_threshold_doubled": "optional u64" } }
        },
        "example_input": {
            "mode": "complex",
            "space": {
                "nodes": ["a", "b", "c"],
                "edges": [
                    { "id": "ab", "from": "a", "to": "b" },
                    { "id": "bc", "from": "b", "to": "c" },
                    { "id": "ca", "from": "c", "to": "a" }
                ]
            }
        }
    })
}

fn schema_dowker() -> Value {
    json!({
        "primitive": "dowker",
        "description": "Dowker simplicial homology (H0, H1, H2 over Z2) over bipartite FormalContext relations (objects x shared attributes).",
        "modes": ["homology"],
        "input_schema": {
            "context": { "objects": ["Id"], "attributes": ["Id"], "incidences": { "obj_id": ["attr_id"] } },
            "max_objects": "optional usize (default 64)",
            "max_simplices": "optional usize (default 512)"
        },
        "example_input": {
            "context": {
                "objects": ["a", "b", "c"],
                "attributes": ["x", "y", "z"],
                "incidences": {
                    "a": ["x", "z"],
                    "b": ["x", "y"],
                    "c": ["y", "z"]
                }
            }
        }
    })
}

fn schema_curvature() -> Value {
    json!({
        "primitive": "curvature",
        "description": "Exact Shewchuk Forman-Ricci curvature on graphs/2-complexes and Ollivier-Ricci curvature over SpaceSpec.",
        "modes": ["forman", "ollivier"],
        "input_schema": {
            "mode=forman": { "mode": "forman", "input": { "cell_ids_0": ["Id"], "edges_1": [{ "edge_id": "Id", "from_idx": "usize", "to_idx": "usize" }], "faces_2": "optional", "max_witnesses": "usize" } },
            "mode=ollivier": { "mode": "ollivier", "space": "SpaceSpec", "alpha": "optional f64 (default 0.5)", "max_witnesses": "optional usize (default 16)" }
        },
        "example_input": {
            "mode": "forman",
            "input": {
                "cell_ids_0": ["a", "b", "c"],
                "edges_1": [
                    { "edge_id": "e1", "from_idx": 0, "to_idx": 1 },
                    { "edge_id": "e2", "from_idx": 1, "to_idx": 2 }
                ],
                "max_witnesses": 8
            }
        }
    })
}

fn schema_transport() -> Value {
    json!({
        "primitive": "transport",
        "description": "Log-domain stabilized Sinkhorn optimal transport and space Wasserstein distance.",
        "modes": ["sinkhorn", "wasserstein"],
        "notes": ["Pass --compact to omit result.coupling (sinkhorn) or result.transport.coupling (wasserstein)."],
        "input_schema": {
            "mode=sinkhorn": { "mode": "sinkhorn", "source": ["f64"], "target": ["f64"], "cost_matrix": [["f64"]], "epsilon": "optional f64 (0.1)" },
            "mode=wasserstein": { "mode": "wasserstein", "space": "SpaceSpec", "source_weights": { "cell_id": "f64" }, "target_weights": { "cell_id": "f64" } }
        },
        "example_input": {
            "mode": "sinkhorn",
            "source": [0.5, 0.5],
            "target": [0.5, 0.5],
            "cost_matrix": [[0.0, 1.0], [1.0, 0.0]],
            "epsilon": 0.1
        }
    })
}

fn schema_sheaf() -> Value {
    json!({
        "primitive": "sheaf",
        "description": "Cellular sheaf cohomology over F2, typed effect/layer/lock sheaf checks, and real-valued Dirichlet diffusion.",
        "modes": ["cohomology", "typed", "diffusion"],
        "input_schema": {
            "mode=cohomology": { "mode": "cohomology", "sheaf": { "space_id": "Id", "vertex_stalk_dims": { "v": "usize" }, "edge_stalk_dims": { "e": "usize" }, "restrictions": [{ "edge_id": "Id", "from_vertex": "Id", "to_vertex": "Id", "from_matrix": [["u8"]], "to_matrix": [["u8"]] }] } },
            "mode=typed": { "mode": "typed", "input": { "space_id": "Id", "nodes": [{ "id": "Id", "layer_rank": "u32", "effect_bits": "u32", "lock_ranks": ["u32"] }], "edges": [{ "edge_id": "Id", "from": "Id", "to": "Id", "allowed_effect_mask": "u32", "requires_monotone_layer": "bool" }] } },
            "mode=diffusion": { "mode": "diffusion", "input": "SheafDiffusionInput" }
        },
        "example_input": {
            "mode": "cohomology",
            "sheaf": {
                "space_id": "s1",
                "vertex_stalk_dims": { "a": 1, "b": 1 },
                "edge_stalk_dims": { "e1": 1 },
                "restrictions": [{
                    "edge_id": "e1", "from_vertex": "a", "to_vertex": "b",
                    "from_matrix": [[1]], "to_matrix": [[1]]
                }]
            }
        }
    })
}

fn schema_spectral() -> Value {
    json!({
        "primitive": "spectral",
        "description": "Discrete Hodge 1-chain decomposition (grad/curl/harmonic), local Personalized PageRank, and bounded effective resistance.",
        "modes": ["hodge", "ppr", "resistance"],
        "input_schema": {
            "mode=hodge": { "mode": "hodge", "input": { "cell_ids_0": ["Id"], "edges_1": [{ "edge_id": "Id", "from_idx": "usize", "to_idx": "usize" }], "faces_2": "optional", "edge_flow": ["f64"], "max_iterations": "usize", "tolerance": "f64" } },
            "mode=ppr": { "mode": "ppr", "space": "SpaceSpec", "seed_cell_ids": ["Id"], "alpha": "optional f64 (0.15)" },
            "mode=resistance": { "mode": "resistance", "space": "SpaceSpec", "seed_cell_ids": ["Id"], "target_cell_ids": ["Id"] }
        },
        "example_input": {
            "mode": "hodge",
            "input": {
                "cell_ids_0": ["a", "b", "c"],
                "edges_1": [
                    { "edge_id": "e0", "from_idx": 0, "to_idx": 1 },
                    { "edge_id": "e1", "from_idx": 1, "to_idx": 2 },
                    { "edge_id": "e2", "from_idx": 2, "to_idx": 0 }
                ],
                "faces_2": [
                    { "face_id": "f0", "boundary_edges": [[0, 1], [1, 1], [2, 1]] }
                ],
                "edge_flow": [1.0, 1.0, 1.0],
                "max_iterations": 200,
                "tolerance": 1e-6
            }
        }
    })
}

fn schema_gluing() -> Value {
    json!({
        "primitive": "gluing",
        "description": "Local-to-global gluing verification over CorrespondenceCell and deterministic correspondence candidate detection.",
        "modes": ["check", "detect"],
        "input_schema": {
            "mode=check": { "mode": "check", "cell": "CorrespondenceCell" },
            "mode=detect": { "mode": "detect", "input": "CorrespondenceDetectionInput" }
        },
        "example_input": {
            "mode": "detect",
            "input": {
                "context": "ctx:demo",
                "provenance": "prov:demo",
                "scope": "all",
                "subjects": []
            }
        }
    })
}
