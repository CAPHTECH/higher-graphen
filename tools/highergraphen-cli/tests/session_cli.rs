//! Integration test for `highergraphen session` SQLite-backed multi-turn reasoning CLI (#34).

use serde_json::{json, Value};
use std::{
    io::Write,
    process::{Command, Stdio},
};

const BIN: &str = env!("CARGO_BIN_EXE_highergraphen");

fn call_session(db: &str, session_id: &str, payload: &Value) -> Value {
    let mut child = Command::new(BIN)
        .args(["session", "--db", db, "--session", session_id])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn");
    child
        .stdin
        .as_mut()
        .expect("stdin")
        .write_all(payload.to_string().as_bytes())
        .expect("write");
    let out = child.wait_with_output().expect("wait");
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).expect("valid JSON")
}

#[test]
fn session_cli_runs_full_branch_verify_revise_rollback_loop() {
    let dir = std::env::temp_dir().join(format!("hg-session-cli-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("mkdir");
    let db = dir.join("s.sqlite");
    let db_str = db.to_str().unwrap();

    let created = call_session(db_str, "s1", &json!({ "op": "create", "note": "demo" }));
    assert_eq!(created["seq"], 1);

    let a1 = call_session(
        db_str,
        "s1",
        &json!({
            "op": "assert",
            "request": {
                "id": "c1", "kind": "clause",
                "payload": { "id": "c1", "literals": [{ "variable": "x", "negated": false }] },
                "provenance": "doc1"
            }
        }),
    );
    assert_eq!(a1["review_status"], "unreviewed");
    let _ = call_session(
        db_str,
        "s1",
        &json!({
            "op": "assert",
            "request": {
                "id": "c2", "kind": "clause",
                "payload": { "id": "c2", "literals": [{ "variable": "x", "negated": true }] },
                "provenance": "doc2"
            }
        }),
    );

    let v = call_session(db_str, "s1", &json!({ "op": "verify" }));
    assert_eq!(v["status"], "obstructed");
    assert_eq!(v["sat_mus"]["clause_ids"], json!(["c1", "c2"]));

    let _ = call_session(
        db_str,
        "s1",
        &json!({ "op": "branch", "from": "main", "to": "alt" }),
    );
    let _ = call_session(
        db_str,
        "s1",
        &json!({
            "op": "review",
            "branch": "alt",
            "item_id": "c1",
            "decision": "accepted",
            "reviewer_id": "bob",
            "reason": "kept"
        }),
    );
    let diff = call_session(
        db_str,
        "s1",
        &json!({ "op": "diff", "from": "main", "to": "alt" }),
    );
    assert_eq!(diff["review_status_changes"].as_array().unwrap().len(), 1);

    let rb = call_session(
        db_str,
        "s1",
        &json!({ "op": "rollback", "branch": "main", "seq": 1 }),
    );
    assert!(rb["seq"].as_i64().unwrap() > 1);
    let exp = call_session(db_str, "s1", &json!({ "op": "export", "branch": "main" }));
    assert!(exp["state"]["clauses"].as_array().unwrap().is_empty());

    let _ = std::fs::remove_dir_all(&dir);
}
