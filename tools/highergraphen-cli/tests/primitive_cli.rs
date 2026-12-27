//! Integration tests for the AI-friendly `catalog`, `schema`, and `primitive` CLI surface.

use serde_json::{json, Value};
use std::{
    io::Write,
    process::{Command, Output, Stdio},
};

const BIN: &str = env!("CARGO_BIN_EXE_highergraphen");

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

fn assert_clean_obstructions(env: &Value) {
    for obs in env["obstructions"].as_array().expect("obstructions array") {
        let obj = obs.as_object().expect("obstruction object");
        for key in [
            "location_cell_ids",
            "location_context_ids",
            "related_morphisms",
        ] {
            if let Some(val) = obj.get(key) {
                assert!(
                    !val.as_array().is_some_and(Vec::is_empty),
                    "empty boilerplate array {key} should be stripped"
                );
            }
        }
    }
}

#[test]
fn catalog_lists_all_six_pilot_primitives_and_schema_id() {
    let out = run_cli(&["catalog", "--format", "json"], None);
    let json = parse_stdout(&out);
    assert_eq!(json["schema"], "highergraphen.primitive.catalog.v1");
    assert_eq!(json["supports_compact"], true);
    let names: Vec<&str> = json["primitives"]
        .as_array()
        .expect("primitives array")
        .iter()
        .map(|p| p["name"].as_str().expect("name"))
        .collect();
    assert_eq!(names.len(), 30);
    for core in [
        "sat",
        "argumentation",
        "ontology",
        "deontic",
        "constraint",
        "voi",
    ] {
        assert!(names.contains(&core), "missing core primitive {core}");
    }
}

#[test]
fn every_schema_example_runs_in_normal_and_compact_modes() {
    for name in [
        "sat",
        "argumentation",
        "ontology",
        "deontic",
        "constraint",
        "voi",
    ] {
        let schema_out = run_cli(&["schema", name, "--format", "json"], None);
        let schema = parse_stdout(&schema_out);
        let example = serde_json::to_string(&schema["example_input"]).expect("serialize example");

        for args in [
            vec!["primitive", name],
            vec!["primitive", name, "--compact"],
        ] {
            let run_out = run_cli(&args, Some(&example));
            let env = parse_stdout(&run_out);
            assert_eq!(env["schema"], "highergraphen.primitive.envelope.v1");
            assert_eq!(env["primitive"], name);
            assert!(env["proof_determinism"].is_string());
            assert!(env["candidate_review_status"].is_string());
            assert!(env["summary"].is_string());
            assert!(
                env["result"].get("obstructions").is_none(),
                "{name} must not duplicate obstructions inside result"
            );
            assert_clean_obstructions(&env);
        }
    }
}

#[test]
fn sat_analyze_deduplicates_mus_and_mcs_and_separates_review_status() {
    let payload = json!({
        "mode": "analyze",
        "formula": {
            "clauses": [
                { "id": "c1", "literals": [{ "variable": "a", "negated": false }] },
                { "id": "c2", "literals": [{ "variable": "a", "negated": false }, { "variable": "b", "negated": false }] },
                { "id": "c3", "literals": [{ "variable": "a", "negated": true }] }
            ]
        }
    });
    let out = run_cli(&["primitive", "sat"], Some(&payload.to_string()));
    let env = parse_stdout(&out);
    assert_eq!(env["status"], "obstructed");
    assert_eq!(env["proof_determinism"], "exact");
    assert_eq!(env["candidate_review_status"], "unreviewed");
    assert!(env["result"]["mus"].get("obstruction").is_none());
    assert!(env["result"]["mcs"].get("candidates").is_none());
    assert_eq!(
        env["result"]["mus"]["clause_ids"]
            .as_array()
            .expect("mus")
            .len(),
        2
    );
    assert!(!env["unreviewed_candidates"]
        .as_array()
        .expect("mcs")
        .is_empty());
    assert_clean_obstructions(&env);
}

#[test]
fn voi_compact_omits_claim_reports_and_allows_omitted_evidence_kind() {
    let payload = json!({
        "claims": [
            { "claim_id": "c1", "prior_confidence": 0.5, "posterior_confidence": 0.5, "uncertainty_measure": "binary_entropy" },
            { "claim_id": "c2", "prior_confidence": 0.5, "posterior_confidence": 0.5, "uncertainty_measure": "binary_entropy" }
        ],
        "actions": [
            {
                "id": "q_pair",
                "target_claim_ids": ["c1", "c2"],
                "estimated_cost": 0.25,
                "expected_posterior_confidence": 0.95
            }
        ]
    });
    let full_out = run_cli(&["primitive", "voi"], Some(&payload.to_string()));
    let compact_out = run_cli(
        &["primitive", "voi", "--compact"],
        Some(&payload.to_string()),
    );
    let full_env = parse_stdout(&full_out);
    let compact_env = parse_stdout(&compact_out);

    assert!(full_env["result"].get("claim_reports").is_some());
    assert!(compact_env["result"].get("claim_reports").is_none());
    assert_eq!(
        compact_env["information_loss"]["omitted_fields"],
        json!(["result.claim_reports"])
    );
    assert!(compact_out.stdout.len() < full_out.stdout.len());
    assert_eq!(compact_env["proof_determinism"], "exact");
    assert_eq!(compact_env["candidate_review_status"], "unreviewed");
}

#[test]
fn multi_primitive_composition_covers_all_six_pilot_primitives() {
    let ontology = json!({
        "ontology": {
            "tbox": [
                { "id": "a1", "kind": { "sub_class_of": { "sub": "custom", "sup": "eligible" } } },
                { "id": "a2", "kind": { "sub_class_of": { "sub": "custom", "sup": "ineligible" } } },
                { "id": "a3", "kind": { "disjoint": { "left": "eligible", "right": "ineligible" } } }
            ],
            "abox": []
        }
    });
    let ont_env = parse_stdout(&run_cli(
        &["primitive", "ontology", "--compact"],
        Some(&ontology.to_string()),
    ));
    assert_eq!(ont_env["status"], "obstructed");
    assert_eq!(ont_env["proof_determinism"], "exact");
    assert_eq!(ont_env["candidate_review_status"], "unreviewed");
    assert!(ont_env["result"].get("subsumptions").is_none());
    assert_clean_obstructions(&ont_env);

    let arg = json!({
        "mode": "defeasible",
        "theory": {
            "facts": [
                { "atom": "base_ok", "negated": false },
                { "atom": "high_usage", "negated": false },
                { "atom": "outage", "negated": false }
            ],
            "rules": [
                { "id": "r1", "strength": "defeasible", "antecedents": [{ "atom": "base_ok", "negated": false }], "consequent": { "atom": "refund", "negated": false } },
                { "id": "r2", "strength": "defeasible", "antecedents": [{ "atom": "high_usage", "negated": false }], "consequent": { "atom": "refund", "negated": true } },
                { "id": "r3", "strength": "defeasible", "antecedents": [{ "atom": "outage", "negated": false }], "consequent": { "atom": "refund", "negated": false } }
            ],
            "superiorities": [
                { "superior": "r2", "inferior": "r1" },
                { "superior": "r3", "inferior": "r2" }
            ]
        }
    });
    let arg_env = parse_stdout(&run_cli(
        &["primitive", "argumentation"],
        Some(&arg.to_string()),
    ));
    assert_eq!(arg_env["status"], "consistent");
    assert_eq!(arg_env["proof_determinism"], "exact");
    assert_eq!(arg_env["candidate_review_status"], "none");

    let diff = json!({
        "mode": "difference",
        "system": {
            "constraints": [
                { "id": "c1", "lhs": "b", "rhs": "a", "upper_bound": 2 },
                { "id": "c2", "lhs": "c", "rhs": "b", "upper_bound": 3 },
                { "id": "c3", "lhs": "a", "rhs": "c", "upper_bound": -10 }
            ]
        }
    });
    let diff_env = parse_stdout(&run_cli(
        &["primitive", "constraint"],
        Some(&diff.to_string()),
    ));
    assert_eq!(diff_env["status"], "obstructed");
    assert_eq!(diff_env["result"]["negative_cycle"]["total_weight"], -5);
    assert!(diff_env["result"].get("obstructions").is_none());

    let allen = json!({
        "mode": "allen",
        "network": {
            "intervals": ["x", "y", "z"],
            "edges": [
                { "id": "e1", "from": "x", "to": "y", "relations": ["before"] },
                { "id": "e2", "from": "y", "to": "z", "relations": ["before"] },
                { "id": "e3", "from": "z", "to": "x", "relations": ["before"] }
            ]
        }
    });
    let allen_env = parse_stdout(&run_cli(
        &["primitive", "constraint", "--compact"],
        Some(&allen.to_string()),
    ));
    assert_eq!(allen_env["status"], "obstructed");
    assert!(allen_env["result"].get("tightened").is_none());

    let deontic = json!({
        "mode": "check",
        "norms": [
            { "id": "n_obl", "scope": "eu", "conditions": ["prod"], "modality": "obligation", "target": { "action": "delete_logs", "negated": false }, "entrenchment": 1, "effective_version": 1 },
            { "id": "n_forb", "scope": "eu", "conditions": ["prod"], "modality": "prohibition", "target": { "action": "delete_logs", "negated": false }, "entrenchment": 1, "effective_version": 1 }
        ],
        "context": { "active_conditions": ["prod"], "supersedes_lower_versions": false }
    });
    let deon_env = parse_stdout(&run_cli(
        &["primitive", "deontic"],
        Some(&deontic.to_string()),
    ));
    assert_eq!(deon_env["status"], "obstructed");
    assert_eq!(
        deon_env["result"]["conflicts"]
            .as_array()
            .expect("conflicts")
            .len(),
        1
    );
}

#[test]
fn structured_self_repair_errors_emit_schema_id_and_field_path() {
    let bad_field = run_cli(&["primitive", "sat"], Some("{\"bad_field\": 1}"));
    assert!(!bad_field.status.success());
    let err: Value = serde_json::from_slice(&bad_field.stderr).expect("structured stderr JSON");
    assert_eq!(err["schema"], "highergraphen.primitive.error.v1");
    assert_eq!(err["error_code"], "invalid_input_json");
    assert_eq!(err["primitive"], "sat");
    assert_eq!(err["field_path"], "bad_field");
    assert_eq!(err["schema_command"], "highergraphen schema sat");

    let missing_field = run_cli(&["primitive", "sat"], Some("{}"));
    assert!(!missing_field.status.success());
    let err2: Value = serde_json::from_slice(&missing_field.stderr).expect("missing field JSON");
    assert_eq!(err2["schema"], "highergraphen.primitive.error.v1");
    assert_eq!(err2["field_path"], "formula");

    let unknown_prim = run_cli(&["primitive", "nope"], Some("{}"));
    assert!(!unknown_prim.status.success());
    let err3: Value = serde_json::from_slice(&unknown_prim.stderr).expect("unknown primitive JSON");
    assert_eq!(err3["schema"], "highergraphen.primitive.error.v1");
    assert_eq!(err3["error_code"], "unknown_primitive");
}

#[test]
fn deontic_entrenchment_supersession_cli_contract() {
    let norms = json!([
        {
            "id": "n_canon",
            "scope": "policy",
            "conditions": [],
            "modality": "permission",
            "target": { "action": "publish", "negated": false },
            "entrenchment": 2,
            "effective_version": 1
        },
        {
            "id": "n_derived",
            "scope": "policy",
            "conditions": [],
            "modality": "prohibition",
            "target": { "action": "publish", "negated": false },
            "entrenchment": 1,
            "effective_version": 1
        }
    ]);

    let disabled_payload = json!({
        "mode": "check",
        "norms": norms,
        "context": {
            "supersedes_lower_entrenchment": false,
            "supersedes_lower_versions": false
        }
    });
    let disabled_env = parse_stdout(&run_cli(
        &["primitive", "deontic"],
        Some(&disabled_payload.to_string()),
    ));
    assert_eq!(disabled_env["status"], "obstructed");
    assert_eq!(
        disabled_env["result"]["conflicts"][0]["kind"],
        "permission_prohibition"
    );
    assert_eq!(
        disabled_env["result"]["active_norm_ids"],
        json!(["n_canon", "n_derived"])
    );
    assert_eq!(disabled_env["result"]["superseded_norm_ids"], json!([]));
    assert!(
        disabled_env["result"].get("superseded_reasons").is_none()
            || disabled_env["result"]["superseded_reasons"] == json!({})
    );

    let default_payload = json!({
        "mode": "check",
        "norms": norms,
        "context": {
            "supersedes_lower_versions": false
        }
    });
    let default_env = parse_stdout(&run_cli(
        &["primitive", "deontic"],
        Some(&default_payload.to_string()),
    ));
    assert_eq!(default_env["status"], "consistent");
    assert_eq!(
        default_env["result"]["superseded_norm_ids"],
        json!(["n_derived"])
    );
    assert_eq!(
        default_env["result"]["superseded_reasons"]["n_derived"],
        json!({
            "winner_norm_id": "n_canon",
            "reason": "higher_entrenchment"
        })
    );
}
