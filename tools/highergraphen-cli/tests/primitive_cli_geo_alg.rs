//! Integration tests for Wave 1 primitives (#29 Geometry & Topology, #30 Algebra & Incremental).

use serde_json::{json, Value};
use std::{
    io::Write,
    process::{Command, Output, Stdio},
};

const BIN: &str = env!("CARGO_BIN_EXE_highergraphen");

const GEO_ALG_PRIMITIVES: &[&str] = &[
    "topology",
    "dowker",
    "curvature",
    "transport",
    "sheaf",
    "spectral",
    "gluing",
    "semiring",
    "tropical",
    "order",
    "fca",
    "egraph",
    "dbsp",
];

fn run_cli(args: &[&str], stdin_payload: Option<&str>) -> Output {
    let mut cmd = Command::new(BIN);
    cmd.args(args).stdout(Stdio::piped()).stderr(Stdio::piped());
    if stdin_payload.is_some() {
        cmd.stdin(Stdio::piped());
    }
    let mut child = cmd.spawn().expect("spawn highergraphen");
    if let Some(payload) = stdin_payload {
        child
            .stdin
            .as_mut()
            .expect("stdin handle")
            .write_all(payload.as_bytes())
            .expect("write stdin");
    }
    child.wait_with_output().expect("wait highergraphen")
}

fn parse_stdout(output: &Output) -> Value {
    assert!(
        output.status.success(),
        "expected success, got {:?}\nstdout: {}\nstderr: {}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).expect("valid stdout JSON")
}

#[test]
fn every_geo_and_alg_schema_example_runs_in_normal_and_compact_modes() {
    for &name in GEO_ALG_PRIMITIVES {
        let schema = parse_stdout(&run_cli(&["schema", name, "--format", "json"], None));
        let example = serde_json::to_string(&schema["example_input"]).expect("serialize example");
        for args in [
            vec!["primitive", name],
            vec!["primitive", name, "--compact"],
        ] {
            let env = parse_stdout(&run_cli(&args, Some(&example)));
            assert_eq!(env["schema"], "highergraphen.primitive.envelope.v1");
            assert_eq!(env["primitive"], name);
            assert!(env["proof_determinism"].is_string());
            assert!(env["candidate_review_status"].is_string());
            assert!(
                env["result"].get("obstructions").is_none(),
                "{name} must not duplicate obstructions inside result"
            );
        }
    }
}

#[test]
fn dowker_detects_unfilled_three_ring_as_obstructed() {
    let payload = json!({
        "context": {
            "objects": ["a", "b", "c"],
            "attributes": ["x", "y", "z"],
            "incidences": { "a": ["x", "z"], "b": ["x", "y"], "c": ["y", "z"] }
        }
    });
    let env = parse_stdout(&run_cli(
        &["primitive", "dowker"],
        Some(&payload.to_string()),
    ));
    assert_eq!(env["status"], "obstructed");
    assert!(env["result"]["betti_1"].as_u64().expect("betti_1") >= 1);
    assert!(!env["result"]["leaky_cycle_witnesses"]
        .as_array()
        .expect("witnesses")
        .is_empty());
}

#[test]
fn sheaf_and_hodge_detect_frustration_and_curl() {
    let sheaf = json!({
        "mode": "cohomology",
        "sheaf": {
            "space_id": "s1",
            "vertex_stalk_dims": { "a": 1, "b": 1, "c": 1 },
            "edge_stalk_dims": { "e1": 1, "e2": 1, "e3": 1 },
            "restrictions": [
                { "edge_id": "e1", "from_vertex": "a", "to_vertex": "b", "from_matrix": [[1]], "to_matrix": [[1]] },
                { "edge_id": "e2", "from_vertex": "b", "to_vertex": "c", "from_matrix": [[1]], "to_matrix": [[1]] },
                { "edge_id": "e3", "from_vertex": "c", "to_vertex": "a", "from_matrix": [[1]], "to_matrix": [[1]] }
            ]
        }
    });
    let s_env = parse_stdout(&run_cli(&["primitive", "sheaf"], Some(&sheaf.to_string())));
    assert_eq!(s_env["status"], "obstructed");
    assert!(s_env["result"]["h1_dimension"].as_u64().expect("h1") >= 1);

    let hodge = json!({
        "mode": "hodge",
        "input": {
            "cell_ids_0": ["a", "b", "c"],
            "edges_1": [
                { "edge_id": "e0", "from_idx": 0, "to_idx": 1 },
                { "edge_id": "e1", "from_idx": 1, "to_idx": 2 },
                { "edge_id": "e2", "from_idx": 2, "to_idx": 0 }
            ],
            "faces_2": [{ "face_id": "f0", "boundary_edges": [[0, 1], [1, 1], [2, 1]] }],
            "edge_flow": [1.0, 1.0, 1.0],
            "max_iterations": 200,
            "tolerance": 1e-6
        }
    });
    let h_env = parse_stdout(&run_cli(
        &["primitive", "spectral"],
        Some(&hodge.to_string()),
    ));
    assert!(
        h_env["result"]["curl_energy"]
            .as_f64()
            .expect("curl_energy")
            > 0.5
    );
}

#[test]
fn tropical_order_fca_egraph_and_dbsp_produce_expected_witnesses() {
    let dag = json!({
        "mode": "dag_critical_path",
        "graph": {
            "node_ids": ["s", "m", "t"],
            "edges": [
                { "id": "e1", "from": "s", "to": "m", "weight": 4 },
                { "id": "e2", "from": "m", "to": "t", "weight": 6 },
                { "id": "e3", "from": "s", "to": "t", "weight": 3 }
            ]
        }
    });
    let d_env = parse_stdout(&run_cli(&["primitive", "tropical"], Some(&dag.to_string())));
    assert_eq!(d_env["result"]["makespan"], 10);
    assert_eq!(
        d_env["result"]["sensitivity"]["e1"]["is_sole_bottleneck"],
        true
    );
    assert_eq!(
        d_env["result"]["sensitivity"]["e2"]["is_sole_bottleneck"],
        true
    );

    let cyc = json!({
        "mode": "max_cycle_mean",
        "graph": {
            "node_ids": ["a", "b"],
            "edges": [
                { "id": "ab", "from": "a", "to": "b", "weight": 5 },
                { "id": "ba", "from": "b", "to": "a", "weight": 3 }
            ]
        }
    });
    let c_env = parse_stdout(&run_cli(&["primitive", "tropical"], Some(&cyc.to_string())));
    assert_eq!(c_env["result"]["lambda_max"]["numerator"], 4);
    assert_eq!(c_env["result"]["lambda_max"]["denominator"], 1);

    let order = json!({
        "pairs": [
            { "lower": "a", "upper": "b" },
            { "lower": "b", "upper": "a" }
        ]
    });
    let o_env = parse_stdout(&run_cli(&["primitive", "order"], Some(&order.to_string())));
    assert_eq!(o_env["status"], "obstructed");
    assert!(!o_env["result"]["antisymmetry_violations"]
        .as_array()
        .expect("violations")
        .is_empty());

    let dbsp = json!({
        "mode": "transitive_closure",
        "max_depth": 4,
        "initial_edges": [["a", "b"], ["b", "c"]],
        "deltas": [{ "from": "b", "to": "c", "weight": -1 }, { "from": "a", "to": "d", "weight": 1 }]
    });
    let tc_env = parse_stdout(&run_cli(&["primitive", "dbsp"], Some(&dbsp.to_string())));
    let pairs: Vec<(&str, &str)> = tc_env["result"]["reachable"]
        .as_array()
        .expect("reachable")
        .iter()
        .map(|r| (r["from"].as_str().unwrap(), r["to"].as_str().unwrap()))
        .collect();
    assert!(pairs.contains(&("a", "b")));
    assert!(pairs.contains(&("a", "d")));
    assert!(!pairs.contains(&("a", "c")));
}
