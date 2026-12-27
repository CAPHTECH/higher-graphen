//! Integration tests for `--audience ai_agent` token-budgeted projections (#33).

use serde_json::{json, Value};
use std::{
    io::Write,
    process::{Command, Output, Stdio},
};

const BIN: &str = env!("CARGO_BIN_EXE_highergraphen");

fn run_cli(args: &[&str], stdin_payload: &str) -> Output {
    let mut child = Command::new(BIN)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn highergraphen");
    child
        .stdin
        .as_mut()
        .expect("stdin")
        .write_all(stdin_payload.as_bytes())
        .expect("write");
    child.wait_with_output().expect("wait")
}

fn parse_stdout(out: &Output) -> Value {
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).expect("valid JSON")
}

#[test]
fn ai_agent_projection_works_for_sat_voi_and_cochange() {
    let sat = json!({
        "mode": "analyze",
        "formula": {
            "clauses": [
                { "id": "c1", "literals": [{ "variable": "a", "negated": false }] },
                { "id": "c2", "literals": [{ "variable": "a", "negated": true }] }
            ]
        }
    });
    let s = parse_stdout(&run_cli(
        &["primitive", "sat", "--audience", "ai_agent"],
        &sat.to_string(),
    ));
    assert_eq!(s["schema"], "highergraphen.ai_agent.projection.v1");
    assert_eq!(s["audience"], "ai_agent");
    assert_eq!(s["status"], "obstructed");
    assert_eq!(s["candidate_review_status"], "unreviewed");
    assert_eq!(s["minimal_witnesses"].as_array().unwrap().len(), 1);
    assert_eq!(s["unreviewed_candidates"].as_array().unwrap().len(), 2);

    let voi = json!({
        "claims": [
            { "claim_id": "c1", "prior_confidence": 0.5, "posterior_confidence": 0.5, "uncertainty_measure": "binary_entropy" }
        ],
        "actions": [
            { "id": "q1", "target_claim_ids": ["c1"], "estimated_cost": 0.1, "expected_posterior_confidence": 0.95 }
        ]
    });
    let v = parse_stdout(&run_cli(
        &["primitive", "voi", "--audience", "ai_agent"],
        &voi.to_string(),
    ));
    assert_eq!(v["schema"], "highergraphen.ai_agent.projection.v1");
    assert!(v["unreviewed_candidates"].as_array().unwrap().is_empty());
    assert_eq!(v["next_questions"].as_array().unwrap().len(), 1);
    assert_eq!(v["next_questions"][0]["action_id"], "q1");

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
    let c = parse_stdout(&run_cli(
        &["primitive", "graph_analytics", "--audience", "ai_agent"],
        &cc.to_string(),
    ));
    assert_eq!(c["unreviewed_candidates"][0]["kind"], "cochange_coupling");
    assert_eq!(c["unreviewed_candidates"][0]["review_status"], "unreviewed");
}

#[test]
fn ai_agent_projection_enforces_max_items_and_max_tokens_with_loss_report() {
    let sat = json!({
        "mode": "analyze",
        "formula": {
            "clauses": [
                { "id": "c1", "literals": [{ "variable": "a", "negated": false }] },
                { "id": "c2", "literals": [{ "variable": "a", "negated": true }] }
            ]
        }
    });
    let capped = parse_stdout(&run_cli(
        &[
            "primitive",
            "sat",
            "--audience",
            "ai_agent",
            "--max-items",
            "1",
        ],
        &sat.to_string(),
    ));
    assert_eq!(capped["minimal_witnesses"].as_array().unwrap().len(), 1);
    assert!(capped["unreviewed_candidates"]
        .as_array()
        .unwrap()
        .is_empty());
    assert_eq!(capped["information_loss"]["omitted_candidate_count"], 2);
    assert_eq!(capped["information_loss"]["budget_enforced"], true);

    let token_capped = parse_stdout(&run_cli(
        &[
            "primitive",
            "sat",
            "--audience",
            "ai_agent",
            "--max-tokens",
            "120",
        ],
        &sat.to_string(),
    ));
    assert_eq!(token_capped["information_loss"]["budget_enforced"], true);
    assert_eq!(token_capped["information_loss"]["max_tokens"], 120);
}
