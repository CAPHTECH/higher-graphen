//! Integration test for `highergraphen session` SQLite-backed multi-turn reasoning CLI (#34).

use serde_json::{json, Value};
use std::{
    io::Write,
    process::{Command, Stdio},
};

const BIN: &str = env!("CARGO_BIN_EXE_highergraphen");

fn call_session_raw(db: &str, session_id: &str, payload: &Value) -> (bool, Value) {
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
    let raw = if out.status.success() {
        &out.stdout
    } else {
        &out.stderr
    };
    let parsed: Value = serde_json::from_slice(raw).expect("valid JSON");
    (out.status.success(), parsed)
}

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

#[test]
fn session_cli_verify_supports_supersedes_lower_entrenchment_flag() {
    let dir = std::env::temp_dir().join(format!("hg-session-cli-ent-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("mkdir");
    let db = dir.join("s.sqlite");
    let db_str = db.to_str().unwrap();

    let _ = call_session(db_str, "s1", &json!({ "op": "create", "note": "ent" }));
    let _ = call_session(
        db_str,
        "s1",
        &json!({
            "op": "assert",
            "request": {
                "id": "n_canon", "kind": "norm",
                "payload": {
                    "id": "n_canon", "scope": "policy", "conditions": [],
                    "modality": "permission", "target": { "action": "publish", "negated": false },
                    "entrenchment": 2, "effective_version": 1
                },
                "provenance": "canon"
            }
        }),
    );
    let _ = call_session(
        db_str,
        "s1",
        &json!({
            "op": "assert",
            "request": {
                "id": "n_derived", "kind": "norm",
                "payload": {
                    "id": "n_derived", "scope": "policy", "conditions": [],
                    "modality": "prohibition", "target": { "action": "publish", "negated": false },
                    "entrenchment": 1, "effective_version": 1
                },
                "provenance": "derived"
            }
        }),
    );

    let default_v = call_session(db_str, "s1", &json!({ "op": "verify" }));
    assert_eq!(default_v["status"], "consistent");
    assert_eq!(
        default_v["deontic"]["superseded_reasons"]["n_derived"],
        json!({ "winner_norm_id": "n_canon", "reason": "higher_entrenchment" })
    );

    let strict_v = call_session(
        db_str,
        "s1",
        &json!({
            "op": "verify",
            "request": {
                "supersedes_lower_versions": false,
                "supersedes_lower_entrenchment": false
            }
        }),
    );
    assert_eq!(strict_v["status"], "obstructed");
    assert_eq!(
        strict_v["deontic"]["conflicts"].as_array().unwrap().len(),
        1
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn session_cli_supports_cas_branch_collision_rollback_audit_and_histories() {
    let dir = std::env::temp_dir().join(format!("hg-session-cli-v7-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("mkdir");
    let db = dir.join("s.sqlite");
    let db_str = db.to_str().unwrap();

    let created = call_session(db_str, "s_v7", &json!({ "op": "create", "note": "v7" }));
    assert_eq!(created["seq"], 1);

    // Matching expected_seq=1 succeeds -> seq=2.
    let (ok, res) = call_session_raw(
        db_str,
        "s_v7",
        &json!({
            "op": "assert",
            "expected_seq": 1,
            "request": {
                "id": "c1", "kind": "clause",
                "payload": { "id": "c1", "literals": [{ "variable": "a", "negated": false }] },
                "provenance": "doc1"
            }
        }),
    );
    assert!(ok, "expected CAS match to succeed: {res}");
    assert_eq!(res["seq"], 2);

    // Stale expected_seq=1 fails with JSON error.
    let (ok, err) = call_session_raw(
        db_str,
        "s_v7",
        &json!({
            "op": "assert",
            "expected_seq": 1,
            "request": {
                "id": "c2", "kind": "clause",
                "payload": { "id": "c2", "literals": [{ "variable": "b", "negated": false }] },
                "provenance": "doc2"
            }
        }),
    );
    assert!(!ok, "expected stale CAS to fail");
    assert_eq!(err["schema"], "highergraphen.primitive.error.v1");

    // Duplicate branch collision fails.
    let (ok, _) = call_session_raw(
        db_str,
        "s_v7",
        &json!({ "op": "branch", "from": "main", "to": "main" }),
    );
    assert!(!ok, "duplicate branch must fail");

    // Rollback records compensating rolled_back review row.
    let rb = call_session(db_str, "s_v7", &json!({ "op": "rollback", "seq": 1 }));
    let rb_seq = rb["seq"].as_i64().unwrap();
    let exp = call_session(db_str, "s_v7", &json!({ "op": "export" }));
    assert!(exp["reviews"]
        .as_array()
        .unwrap()
        .iter()
        .any(|r| r["decision"] == "rolled_back" && r["seq"] == rb_seq));

    // Append-only ledger history query ops return valid JSON arrays.
    let rh = call_session(
        db_str,
        "s_v7",
        &json!({ "op": "resolution_history", "space_id": "sp:empty" }),
    );
    assert_eq!(rh["entries"], json!([]));
    let eh = call_session(
        db_str,
        "s_v7",
        &json!({ "op": "evidence_history", "space_id": "sp:empty" }),
    );
    assert_eq!(eh["entries"], json!([]));

    let _ = std::fs::remove_dir_all(&dir);
}
