use super::*;
use serde_json::json;

fn id(s: &str) -> Id {
    Id::new(s).expect("valid id")
}

#[test]
fn full_multi_turn_session_lifecycle() {
    let dir = std::env::temp_dir().join(format!("hg-session-test-{}", std::process::id()));
    let db = dir.join("sessions.sqlite");
    let _ = std::fs::remove_dir_all(&dir);
    let mgr = SessionManager::open(&db).expect("open session manager");
    seed_conflicting_session(&mgr);

    let mut cond = BTreeSet::new();
    cond.insert(id("prod"));
    let v = mgr.verify("s1", None, cond, false).expect("verify");
    assert_eq!(v.status, "obstructed");
    assert!(v.obstruction_count >= 1);

    let voi = mgr.ask_voi("s1", None, 1.0).expect("ask_voi");
    assert_eq!(voi.recommended_action_ids, vec![id("q1")]);

    mgr.branch("s1", "main", "hyp_a", false).expect("branch");
    let (_, rev) = mgr
        .revise(
            "s1",
            Some("hyp_a"),
            &RevisionOperation::Revise(BeliefItem {
                id: id("b2"),
                proposition: id("del"),
                negated: true,
                entrenchment: 1,
                version: 2,
                source: None,
            }),
            true,
        )
        .expect("revise");
    assert!(rev.superseded_ids.contains(&id("b1")));

    mgr.review_item(
        "s1",
        Some("hyp_a"),
        &id("b2"),
        CompletionReviewDecision::Accepted,
        "alice",
        "legal confirmed v2",
    )
    .expect("review");

    let diff = mgr.diff("s1", "main", "hyp_a").expect("diff");
    assert!(diff.added_item_ids.contains(&id("b2")));
    assert!(diff.removed_item_ids.contains(&id("b1")));

    let rb_seq = mgr.rollback("s1", Some("main"), 1).expect("rollback");
    assert!(rb_seq > 1);
    let exp = mgr.export("s1", Some("main")).expect("export");
    assert!(exp.state.norms.is_empty());

    let _ = std::fs::remove_dir_all(&dir);
}

fn seed_conflicting_session(mgr: &SessionManager) {
    mgr.create("s1", "initial").expect("create");
    mgr.assert_item(
        "s1",
        None,
        id("n_obl"),
        SessionItemKind::Norm,
        json!({
            "id": "n_obl", "scope": "eu", "conditions": ["prod"],
            "modality": "obligation", "target": { "action": "del", "negated": false },
            "entrenchment": 1, "effective_version": 1
        }),
        "doc_a",
    )
    .expect("assert n_obl");
    mgr.assert_item(
        "s1",
        None,
        id("n_forb"),
        SessionItemKind::Norm,
        json!({
            "id": "n_forb", "scope": "eu", "conditions": ["prod"],
            "modality": "prohibition", "target": { "action": "del", "negated": false },
            "entrenchment": 1, "effective_version": 1
        }),
        "doc_b",
    )
    .expect("assert n_forb");
    mgr.assert_item(
        "s1",
        None,
        id("b1"),
        SessionItemKind::Belief,
        json!({ "id": "b1", "proposition": "del", "negated": false, "entrenchment": 1, "version": 1 }),
        "doc_a",
    )
    .expect("assert b1");
    mgr.assert_item(
        "s1",
        None,
        id("c1"),
        SessionItemKind::UncertaintyClaim,
        json!({ "claim_id": "c1", "prior_confidence": 0.5, "posterior_confidence": 0.5, "uncertainty_measure": "binary_entropy" }),
        "doc_a",
    )
    .expect("assert claim");
    mgr.assert_item(
        "s1",
        None,
        id("q1"),
        SessionItemKind::VoiAction,
        json!({ "id": "q1", "target_claim_ids": ["c1"], "expected_evidence_kind": "stakeholder", "estimated_cost": 0.1, "expected_posterior_confidence": 0.95 }),
        "doc_a",
    )
    .expect("assert voi");
}

#[test]
fn assert_rejects_pre_accepted_norm() {
    let dir = std::env::temp_dir().join(format!("hg-session-rej-{}", std::process::id()));
    let db = dir.join("sessions.sqlite");
    let _ = std::fs::remove_dir_all(&dir);
    let mgr = SessionManager::open(&db).expect("open");
    mgr.create("s1", "init").expect("create");
    let res = mgr.assert_item(
        "s1",
        None,
        id("n_bad"),
        SessionItemKind::Norm,
        json!({
            "id": "n_bad", "scope": "eu", "conditions": [],
            "modality": "obligation", "target": { "action": "x", "negated": false },
            "entrenchment": 1, "effective_version": 1, "review_status": "accepted"
        }),
        "untrusted_ai",
    );
    assert!(res.is_err());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn verify_with_policy_respects_supersedes_lower_entrenchment() {
    let dir = std::env::temp_dir().join(format!("hg-session-ent-{}", std::process::id()));
    let db = dir.join("sessions.sqlite");
    let _ = std::fs::remove_dir_all(&dir);
    let mgr = SessionManager::open(&db).expect("open");
    mgr.create("s1", "init").expect("create");
    mgr.assert_item(
        "s1",
        None,
        id("n_canon"),
        SessionItemKind::Norm,
        json!({
            "id": "n_canon", "scope": "policy", "conditions": [],
            "modality": "permission", "target": { "action": "publish", "negated": false },
            "entrenchment": 2, "effective_version": 1
        }),
        "canon",
    )
    .expect("assert canon");
    mgr.assert_item(
        "s1",
        None,
        id("n_derived"),
        SessionItemKind::Norm,
        json!({
            "id": "n_derived", "scope": "policy", "conditions": [],
            "modality": "prohibition", "target": { "action": "publish", "negated": false },
            "entrenchment": 1, "effective_version": 1
        }),
        "derived",
    )
    .expect("assert derived");

    let default_v = mgr
        .verify("s1", None, BTreeSet::new(), false)
        .expect("verify");
    assert_eq!(default_v.status, "consistent");
    let deontic = default_v.deontic.expect("deontic report");
    assert!(deontic.superseded_reasons.contains_key(&id("n_derived")));

    let strict_v = mgr
        .verify_with_policy("s1", None, BTreeSet::new(), false, false)
        .expect("verify_with_policy");
    assert_eq!(strict_v.status, "obstructed");
    let strict_deontic = strict_v.deontic.expect("deontic report");
    assert_eq!(strict_deontic.conflicts.len(), 1);
    assert!(strict_deontic
        .obstructions
        .iter()
        .all(|o| o.provenance.review_status == ReviewStatus::Unreviewed));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn concurrent_assert_item_preserves_all_updates_and_audits_rollback() {
    use std::sync::{Arc, Barrier};
    use std::thread;

    let dir = std::env::temp_dir().join(format!("hg-session-conc-{}", std::process::id()));
    let db = dir.join("sessions.sqlite");
    let _ = std::fs::remove_dir_all(&dir);

    let mgr = SessionManager::open(&db).expect("open");
    mgr.create("s_conc", "init").expect("create");
    // Branch collision must be rejected.
    assert!(mgr.branch("s_conc", "main", "main", false).is_err());

    let n = 8usize;
    let barrier = Arc::new(Barrier::new(n));
    let mut handles = Vec::with_capacity(n);
    for idx in 0..n {
        let db_path = db.clone();
        let b = Arc::clone(&barrier);
        handles.push(thread::spawn(move || {
            let local = SessionManager::open(&db_path).expect("open worker");
            b.wait();
            local
                .assert_item(
                    "s_conc",
                    Some("main"),
                    id(&format!("c_{idx}")),
                    SessionItemKind::Clause,
                    json!({
                        "id": format!("c_{idx}"),
                        "literals": [{ "variable": format!("v_{idx}"), "negated": false }]
                    }),
                    "worker",
                )
                .expect("concurrent assert must succeed without lost update")
        }));
    }
    for h in handles {
        h.join().expect("worker panicked");
    }

    let exp = mgr.export("s_conc", Some("main")).expect("export");
    assert_eq!(exp.state.clauses.len(), n, "no concurrent item may be lost");
    assert_eq!(exp.seq, (n + 1) as i64);

    let rb_seq = mgr.rollback("s_conc", Some("main"), 1).expect("rollback");
    assert_eq!(rb_seq, (n + 2) as i64);
    let exp_after = mgr.export("s_conc", Some("main")).expect("export after rb");
    assert!(exp_after.state.clauses.is_empty());
    assert!(exp_after
        .reviews
        .iter()
        .any(|r| r.decision == "rolled_back" && r.seq == rb_seq));

    let _ = std::fs::remove_dir_all(&dir);
}
