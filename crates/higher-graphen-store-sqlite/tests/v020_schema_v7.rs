//! Integration tests for Schema v7 (`S2`):
//! - Fail-closed rejection of newer schema versions
//! - Schema v6 -> v7 in-place migration (legacy `hg_session_reviews` rebuild & `'migrated'` backfill)
//! - Read-only session queries under an active `BEGIN IMMEDIATE` writer
//! - Atomic CAS snapshot append, branch collision rejection, atomic review & rollback audit rows
//! - Append-only `hg_resolution_history` & `hg_evidence_history` (incl. shared `&self` upsert)
//! - SQLite `FOREIGN KEY` enforcement

use higher_graphen_core::{Confidence, Id, ReviewStatus};
use higher_graphen_evidence::ledger::{EvidenceVerdict, LedgerEvidenceRecord, VerificationScope};
use higher_graphen_store_sqlite::{AcceptedResolution, SqliteSpaceStore, SQLITE_SCHEMA_VERSION};
use higher_graphen_structure::space::{Space, SpaceWriter};
use rusqlite::Connection;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

static TMP_SEQ: AtomicUsize = AtomicUsize::new(0);

fn id(raw: &str) -> Id {
    Id::new(raw).expect("valid id")
}

fn temp_db_path(label: &str) -> PathBuf {
    let n = TMP_SEQ.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("hg_v020_v7_{label}_{}_{}", std::process::id(), n));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("mkdir");
    dir.join("store.db")
}

fn cleanup(path: &Path) {
    if let Some(parent) = path.parent() {
        let _ = fs::remove_dir_all(parent);
    }
}

#[test]
fn newer_schema_version_is_rejected_without_clobbering_meta() {
    let path = temp_db_path("newer_ver");
    {
        let conn = Connection::open(&path).expect("open raw");
        conn.execute_batch(
            "CREATE TABLE hg_meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
             INSERT INTO hg_meta VALUES ('hg_sqlite_schema_version', '99');",
        )
        .expect("seed newer version");
    }

    let err = match SqliteSpaceStore::open(&path) {
        Ok(_) => panic!("opening v99 DB must fail closed"),
        Err(e) => e,
    };
    assert!(
        err.to_string().contains("99"),
        "error should mention stored version 99: {err}"
    );

    let conn = Connection::open(&path).expect("reopen raw");
    let stored: String = conn
        .query_row(
            "SELECT value FROM hg_meta WHERE key = 'hg_sqlite_schema_version'",
            [],
            |r| r.get(0),
        )
        .expect("read meta");
    assert_eq!(stored, "99", "schema version must not be downgraded");
    cleanup(&path);
}

#[test]
fn schema_v6_migrates_in_place_rebuilding_reviews_and_backfilling_history() {
    let path = temp_db_path("migrate_v6_v7");
    {
        let conn = Connection::open(&path).expect("open raw");
        conn.execute_batch(
            "CREATE TABLE hg_meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
             INSERT INTO hg_meta VALUES ('hg_sqlite_schema_version', '6');
             CREATE TABLE hg_spaces (
                 space_pk INTEGER PRIMARY KEY AUTOINCREMENT,
                 space_id TEXT UNIQUE NOT NULL,
                 name TEXT NOT NULL,
                 description TEXT,
                 space_only_contexts_json TEXT NOT NULL DEFAULT '[]',
                 has_undirected INTEGER NOT NULL DEFAULT 0
             );
             CREATE TABLE hg_uris (uri_pk INTEGER PRIMARY KEY AUTOINCREMENT, uri TEXT UNIQUE NOT NULL);
             CREATE TABLE hg_cells (
                 cell_pk INTEGER PRIMARY KEY AUTOINCREMENT,
                 cell_id TEXT UNIQUE NOT NULL,
                 space_pk INTEGER NOT NULL,
                 dimension INTEGER NOT NULL,
                 cell_type TEXT NOT NULL,
                 label TEXT,
                 source_kind TEXT,
                 uri_pk INTEGER,
                 source_local_id TEXT,
                 confidence REAL,
                 provenance_json TEXT,
                 boundary_json TEXT NOT NULL,
                 coboundary_json TEXT NOT NULL,
                 contexts_json TEXT NOT NULL
             );
             CREATE TABLE hg_accepted_resolutions (
                 space_id TEXT NOT NULL,
                 resolution_key TEXT NOT NULL,
                 from_cell_id TEXT NOT NULL,
                 target_cell_id TEXT NOT NULL,
                 relation_type TEXT NOT NULL,
                 confidence REAL NOT NULL,
                 notes TEXT,
                 review_status TEXT NOT NULL,
                 updated_at TEXT NOT NULL,
                 PRIMARY KEY (space_id, resolution_key)
             );
             CREATE TABLE hg_evidence (
                 space_id TEXT NOT NULL,
                 evidence_id TEXT NOT NULL,
                 kind TEXT NOT NULL,
                 subject_cell_id TEXT NOT NULL,
                 target_cell_id TEXT,
                 verdict TEXT NOT NULL,
                 scope TEXT NOT NULL,
                 confidence REAL NOT NULL,
                 observation_count INTEGER,
                 review_status TEXT NOT NULL,
                 source_uri TEXT NOT NULL,
                 recorded_at INTEGER NOT NULL,
                 watermarks_json TEXT NOT NULL DEFAULT '[]',
                 propagation_scopes_json TEXT NOT NULL DEFAULT '[]',
                 witness_json TEXT,
                 PRIMARY KEY (space_id, evidence_id)
             );
             CREATE TABLE hg_sessions (
                 session_id TEXT PRIMARY KEY,
                 active_branch TEXT NOT NULL,
                 note TEXT NOT NULL DEFAULT ''
             );
             CREATE TABLE hg_session_snapshots (
                 session_id TEXT NOT NULL,
                 branch_name TEXT NOT NULL,
                 seq INTEGER NOT NULL,
                 payload_json TEXT NOT NULL,
                 note TEXT NOT NULL DEFAULT '',
                 PRIMARY KEY (session_id, branch_name, seq)
             );
             CREATE TABLE hg_session_reviews (
                 session_id TEXT NOT NULL,
                 branch_name TEXT NOT NULL,
                 item_id TEXT NOT NULL,
                 decision TEXT NOT NULL,
                 reviewer_id TEXT NOT NULL,
                 reason TEXT NOT NULL,
                 seq INTEGER NOT NULL
             );
             INSERT INTO hg_spaces (space_id, name) VALUES ('sp:1', 'Space');
             INSERT INTO hg_accepted_resolutions VALUES
                 ('sp:1', 'rk:1', 'c:a', 'c:b', 'calls', 0.9, 'legacy', 'accepted', '2026-01-01T00:00:00Z');
             INSERT INTO hg_evidence VALUES
                 ('sp:1', 'ev:1', 'xiryu', 'c:a', NULL, 'verified', 'bounded_check', 0.95, 1, 'unreviewed', 's.xry', 1, '[]', '[]', NULL);
             INSERT INTO hg_sessions VALUES ('s1', 'main', 'seed');
             INSERT INTO hg_session_snapshots VALUES ('s1', 'main', 1, '{}', 'init');
             INSERT INTO hg_session_reviews VALUES ('s1', 'main', 'i1', 'accepted', 'alice', 'ok', 1);
             INSERT INTO hg_session_reviews VALUES ('s1', 'main', 'orphan', 'accepted', 'alice', 'bad', 99);",
        )
        .expect("seed v6");
    }

    assert_eq!(SQLITE_SCHEMA_VERSION, "7");
    let store = SqliteSpaceStore::open(&path).expect("migrate v6 -> v7");
    assert_eq!(
        store
            .get_meta("hg_sqlite_schema_version")
            .expect("meta")
            .as_deref(),
        Some("7")
    );

    let reviews = store
        .session_list_reviews("s1", "main")
        .expect("list migrated reviews");
    assert_eq!(reviews.len(), 1, "orphan review row should be filtered out");
    assert_eq!(reviews[0].item_id, "i1");

    let res_hist = store
        .list_resolution_history(&id("sp:1"), Some("rk:1"))
        .expect("list res history");
    assert_eq!(res_hist.len(), 1);
    assert_eq!(res_hist[0].event_kind, "migrated");

    let ev_hist = store
        .list_evidence_history(&id("sp:1"), Some("ev:1"))
        .expect("list ev history");
    assert_eq!(ev_hist.len(), 1);
    assert_eq!(ev_hist[0].event_kind, "migrated");

    cleanup(&path);
}

#[test]
fn session_reads_succeed_under_active_writer_and_cas_review_rollback_work() {
    let path = temp_db_path("session_v7");
    let store = SqliteSpaceStore::open(&path).expect("open");
    store
        .session_create("s1", "main", r#"{"v":0}"#, "init")
        .expect("create");

    // Verify pure read operations succeed while another connection holds BEGIN IMMEDIATE.
    let writer = Connection::open(&path).expect("raw writer");
    writer.execute_batch("BEGIN IMMEDIATE;").expect("lock");
    let reader = SqliteSpaceStore::open(&path).expect("ro open");
    assert_eq!(reader.session_active_branch("s1").expect("active"), "main");
    let (seq, _, _) = reader
        .session_latest_snapshot("s1", "main")
        .expect("latest");
    assert_eq!(seq, 1);
    assert_eq!(
        reader.session_list_branches("s1").expect("branches"),
        vec![("main".to_owned(), 1)]
    );
    assert!(reader
        .session_list_reviews("s1", "main")
        .expect("reviews")
        .is_empty());
    writer.execute_batch("ROLLBACK;").expect("unlock");
    drop(reader);
    drop(writer);

    // CAS append succeeds at expected_seq=1 and fails on stale expected_seq=1.
    let s2 = store
        .session_append_snapshot_cas("s1", "main", 1, r#"{"v":1}"#, "cas_ok")
        .expect("cas 1->2");
    assert_eq!(s2, 2);
    assert!(store
        .session_append_snapshot_cas("s1", "main", 1, r#"{"v":stale}"#, "cas_fail")
        .is_err());

    // Fork branch succeeds once and rejects duplicate branch name.
    assert_eq!(
        store
            .session_fork_branch("s1", "main", "alt", false)
            .expect("fork"),
        1
    );
    assert!(store
        .session_fork_branch("s1", "main", "alt", false)
        .is_err());

    // Atomic review + rollback append compensating audit rows.
    let s3 = store
        .session_commit_review(
            "s1",
            None,
            "item1",
            "accepted",
            "alice",
            "looks good",
            |_b, _s, _r| {
                Ok::<_, higher_graphen_core::CoreError>(r#"{"v":2,"accepted":"item1"}"#.to_owned())
            },
        )
        .expect("commit review");
    assert_eq!(s3, 3);
    let s4 = store
        .session_rollback_to("s1", None, 1, "alice")
        .expect("rollback");
    assert_eq!(s4, 4);

    let reviews = store
        .session_list_reviews("s1", "main")
        .expect("list reviews");
    assert_eq!(reviews.len(), 2);
    assert_eq!(reviews[0].decision, "accepted");
    assert_eq!(reviews[0].seq, 3);
    assert_eq!(reviews[1].decision, "rolled_back");
    assert_eq!(reviews[1].seq, 4);

    cleanup(&path);
}

#[test]
fn append_only_ledger_histories_preserve_overwrites_and_removals() {
    let mut store = SqliteSpaceStore::open_in_memory().expect("open");
    let sp = id("sp:hist");
    store
        .create_space(Space::new(sp.clone(), "hist"))
        .expect("space");

    let r1 = AcceptedResolution::new(
        sp.clone(),
        "rk:1",
        id("c:a"),
        id("c:v1"),
        "calls",
        Confidence::new(0.7).expect("conf"),
        ReviewStatus::Unreviewed,
        "2026-01-01T00:00:00Z",
    );
    let r2 = AcceptedResolution::new(
        sp.clone(),
        "rk:1",
        id("c:a"),
        id("c:v2"),
        "calls",
        Confidence::new(0.95).expect("conf"),
        ReviewStatus::Accepted,
        "2026-01-02T00:00:00Z",
    );
    store.upsert_accepted_resolution(&r1).expect("upsert r1");
    store.upsert_accepted_resolution(&r2).expect("upsert r2");
    assert!(store
        .remove_accepted_resolution(&sp, "rk:1")
        .expect("remove rk:1"));

    let r_hist = store
        .list_resolution_history(&sp, Some("rk:1"))
        .expect("res hist");
    assert_eq!(r_hist.len(), 3);
    assert_eq!(r_hist[0].event_kind, "upsert");
    assert_eq!(r_hist[0].resolution.target_cell_id, id("c:v1"));
    assert_eq!(r_hist[1].event_kind, "upsert");
    assert_eq!(r_hist[1].resolution.target_cell_id, id("c:v2"));
    assert_eq!(r_hist[2].event_kind, "remove");
    assert_eq!(r_hist[2].resolution.target_cell_id, id("c:v2"));

    // Shared `&self` upsert_evidence records history atomically across overwrites.
    let ev1 = LedgerEvidenceRecord::unreviewed(
        "ev:1",
        sp.clone(),
        "xiryu",
        id("c:a"),
        EvidenceVerdict::Observed,
        VerificationScope::StaticReach,
        Confidence::new(0.5).expect("conf"),
        "a.xry",
        10,
    )
    .expect("ev1");
    let ev2 = LedgerEvidenceRecord::unreviewed(
        "ev:1",
        sp.clone(),
        "xiryu",
        id("c:a"),
        EvidenceVerdict::Verified,
        VerificationScope::UnboundedProof,
        Confidence::new(1.0).expect("conf"),
        "a.xry",
        20,
    )
    .expect("ev2");
    let shared: &SqliteSpaceStore = &store;
    shared.upsert_evidence(&ev1).expect("upsert ev1");
    shared.upsert_evidence(&ev2).expect("upsert ev2");
    assert!(store.remove_evidence(&sp, "ev:1").expect("remove ev1"));

    let e_hist = store
        .list_evidence_history(&sp, Some("ev:1"))
        .expect("ev hist");
    assert_eq!(e_hist.len(), 3);
    assert_eq!(e_hist[0].event_kind, "upsert");
    assert_eq!(e_hist[0].record.verdict, EvidenceVerdict::Observed);
    assert_eq!(e_hist[1].event_kind, "upsert");
    assert_eq!(e_hist[1].record.verdict, EvidenceVerdict::Verified);
    assert_eq!(e_hist[2].event_kind, "remove");
    assert_eq!(e_hist[2].record.verdict, EvidenceVerdict::Verified);
}

#[test]
fn foreign_keys_reject_orphan_session_and_history_rows() {
    let store = SqliteSpaceStore::open_in_memory().expect("open");
    let conn = store.connection();

    let orphan_snap = conn.execute(
        "INSERT INTO hg_session_snapshots (session_id, branch_name, seq, payload_json, note)
         VALUES ('missing_session', 'main', 1, '{}', '')",
        [],
    );
    assert!(
        orphan_snap.is_err(),
        "FK must reject orphan session snapshot"
    );

    let orphan_res_hist = conn.execute(
        "INSERT INTO hg_resolution_history
            (space_id, resolution_key, event_kind, from_cell_id, target_cell_id, relation_type, confidence, notes, review_status, updated_at)
         VALUES ('missing_space', 'rk:1', 'upsert', 'a', 'b', 'calls', 0.5, NULL, 'unreviewed', '2026-01-01T00:00:00Z')",
        [],
    );
    assert!(
        orphan_res_hist.is_err(),
        "FK must reject orphan resolution history"
    );

    let orphan_ev_hist = conn.execute(
        "INSERT INTO hg_evidence_history
            (space_id, evidence_id, event_kind, kind, subject_cell_id, target_cell_id, verdict, scope, confidence, observation_count, review_status, source_uri, recorded_at, watermarks_json, propagation_scopes_json, witness_json)
         VALUES ('missing_space', 'ev:1', 'upsert', 'xiryu', 'a', NULL, 'observed', 'static_reach', 0.5, NULL, 'unreviewed', 's.xry', 1, '[]', '[]', NULL)",
        [],
    );
    assert!(
        orphan_ev_hist.is_err(),
        "FK must reject orphan evidence history"
    );
}
