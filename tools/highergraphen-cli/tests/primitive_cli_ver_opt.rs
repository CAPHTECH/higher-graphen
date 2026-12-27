//! Integration tests for Wave 2 primitives (#31 Verification & Graphs, #32 Evidence/Info/Opt).

use serde_json::{json, Value};
use std::{
    io::Write,
    process::{Command, Output, Stdio},
};

const BIN: &str = env!("CARGO_BIN_EXE_highergraphen");

const VER_OPT_PRIMITIVES: &[&str] = &[
    "petri",
    "game",
    "abstract_interpretation",
    "model_checking",
    "slicing",
    "graph_analytics",
    "causal",
    "prover",
    "optimization",
    "mdl",
    "projection",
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
fn every_ver_and_opt_schema_example_runs_in_normal_and_compact_modes() {
    for &name in VER_OPT_PRIMITIVES {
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
fn wave2_witnesses_and_trust_boundaries_hold() {
    // Petri: deadlock + P-invariant
    let petri_inv = json!({
        "mode": "invariants",
        "net": {
            "id": "n1",
            "places": [{ "id": "p1" }, { "id": "p2" }],
            "transitions": [{ "id": "t1" }],
            "pre": { "p1": { "t1": 1 } },
            "post": { "p2": { "t1": 1 } },
            "initial_marking": { "p1": 1, "p2": 0 }
        }
    });
    let p_env = parse_stdout(&run_cli(
        &["primitive", "petri"],
        Some(&petri_inv.to_string()),
    ));
    assert!(!p_env["result"]["p_invariants"]
        .as_array()
        .expect("p_invariants")
        .is_empty());

    // Game: Matching Pennies has no pure Nash equilibrium -> obstructed + cycle
    let mp = json!({
        "game": {
            "space_id": "s_mp",
            "player_ids": ["p1", "p2"],
            "strategy_labels": [["H", "T"], ["H", "T"]],
            "payoffs": [[1.0, -1.0], [-1.0, 1.0], [-1.0, 1.0], [1.0, -1.0]]
        }
    });
    let g_env = parse_stdout(&run_cli(&["primitive", "game"], Some(&mp.to_string())));
    assert_eq!(g_env["status"], "obstructed");
    assert!(g_env["result"]["pure_nash_equilibria"]
        .as_array()
        .expect("nash")
        .is_empty());

    // Model checking: forbidden state reachable -> obstructed
    let mc = json!({
        "space": {
            "nodes": ["s0", "s1", "bad"],
            "edges": [
                { "id": "e1", "from": "s0", "to": "s1" },
                { "id": "e2", "from": "s1", "to": "bad" }
            ]
        },
        "initial_cell_ids": ["s0"],
        "forbidden_cell_ids": ["bad"]
    });
    let mc_env = parse_stdout(&run_cli(
        &["primitive", "model_checking"],
        Some(&mc.to_string()),
    ));
    assert_eq!(mc_env["status"], "obstructed");

    // Co-change: strictly unreviewed
    let cc = json!({
        "mode": "cochange",
        "input": {
            "commits": [
                { "commit_id": "c1", "member_ids": ["a.rs", "b.rs"] },
                { "commit_id": "c2", "member_ids": ["a.rs", "b.rs"] }
            ],
            "min_cochange_count": 2,
            "max_pairs": 10
        }
    });
    let cc_env = parse_stdout(&run_cli(
        &["primitive", "graph_analytics"],
        Some(&cc.to_string()),
    ));
    assert_eq!(cc_env["candidate_review_status"], "unreviewed");
    assert!(!cc_env["unreviewed_candidates"]
        .as_array()
        .expect("candidates")
        .is_empty());

    // Causal: correlation only emits obstruction (never promotes to causal proof)
    let causal = json!({
        "mode": "assess_pair",
        "cause_id": "x",
        "effect_id": "y",
        "graph": {
            "variables": [{ "id": "x", "name": "X" }, { "id": "y", "name": "Y" }],
            "observed_correlations": [{
                "id": "o1",
                "variable_a_id": "x",
                "variable_b_id": "y",
                "direction": "positive",
                "provenance": {
                    "source": { "kind": "custom:obs", "source_local_id": "r1" },
                    "confidence": 0.9,
                    "review_status": "unreviewed"
                }
            }]
        }
    });
    let ca_env = parse_stdout(&run_cli(
        &["primitive", "causal"],
        Some(&causal.to_string()),
    ));
    assert_eq!(ca_env["status"], "obstructed");
    assert_eq!(ca_env["result"]["status"], "observed_correlation_only");

    // Projection: enforces item_budget & reports omitted cells
    let proj = json!({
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
    });
    let pr_env = parse_stdout(&run_cli(
        &["primitive", "projection"],
        Some(&proj.to_string()),
    ));
    assert_eq!(
        pr_env["result"]["included_cell_ids"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert!(pr_env["result"]["omitted_count"].as_u64().unwrap() >= 2);
    assert_eq!(pr_env["proof_determinism"], "bounded");
}
