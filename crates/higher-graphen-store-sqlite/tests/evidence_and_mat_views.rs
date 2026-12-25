//! Integration, migration, and proptest parity tests for Schema v4:
//! `hg_evidence` ledger and persistent DBSP `hg_mat_views`/`hg_mat_reach`.

use higher_graphen_core::{Confidence, Id, ReviewStatus};
use higher_graphen_evidence::ledger::{
    evaluate_assurance, AssuranceEvalConfig, AssuranceSubject, AssuranceTier, EvidenceQuery,
    EvidenceVerdict, LedgerEvidenceRecord, VerificationScope, Watermark,
};
use higher_graphen_store_sqlite::{MaterializedReachSpec, SqliteSpaceStore, SQLITE_SCHEMA_VERSION};
use higher_graphen_structure::space::{
    Cell, DanglingPolicy, Incidence, IncidenceOrientation, Space, SpacePatch, SpaceWriter,
};
use proptest::prelude::*;
use std::collections::BTreeMap;
use std::fs;
use std::sync::atomic::{AtomicUsize, Ordering};

static TMP_SEQ: AtomicUsize = AtomicUsize::new(0);

fn id(raw: &str) -> Id {
    Id::new(raw).expect("valid id")
}

fn cell(space: &str, cid: &str, ctxs: &[&str]) -> Cell {
    Cell {
        id: id(cid),
        space_id: id(space),
        dimension: 0,
        cell_type: "code.function".to_owned(),
        label: Some(cid.to_owned()),
        provenance: None,
        boundary: Vec::new(),
        coboundary: Vec::new(),
        context_ids: ctxs.iter().map(|c| id(c)).collect(),
    }
}

fn inc(
    space: &str,
    iid: &str,
    from: &str,
    to: &str,
    rel: &str,
    orient: IncidenceOrientation,
) -> Incidence {
    Incidence {
        id: id(iid),
        space_id: id(space),
        from_cell_id: id(from),
        to_cell_id: id(to),
        relation_type: rel.to_owned(),
        orientation: orient,
        weight: None,
        provenance: None,
    }
}

fn temp_db_path(label: &str) -> std::path::PathBuf {
    let n = TMP_SEQ.fetch_add(1, Ordering::SeqCst);
    let dir =
        std::env::temp_dir().join(format!("hg_sqlite_v015_{label}_{}_{n}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("mkdir");
    dir.join("space.db")
}

#[test]
fn evidence_ledger_and_mat_reach_drive_all_five_assurance_tiers() {
    let mut store = SqliteSpaceStore::open_in_memory().expect("open");
    assert_eq!(SQLITE_SCHEMA_VERSION, "4");
    let sp = id("space:code");
    store
        .create_space(Space::new(sp.clone(), "Code"))
        .expect("create space");

    let patch = SpacePatch::new(sp.clone())
        .upsert_cell(cell("space:code", "test:t1", &["context:test"]))
        .upsert_cell(cell("space:code", "fn:unbounded", &["context:code"]))
        .upsert_cell(cell("space:code", "fn:bounded", &["context:code"]))
        .upsert_cell(cell("space:code", "fn:executed", &["context:code"]))
        .upsert_cell(cell("space:code", "fn:static", &["context:code"]))
        .upsert_cell(cell("space:code", "fn:unverified", &["context:code"]))
        .upsert_cell(cell("space:code", "fn:blocked", &["context:code"]))
        .upsert_incidence(inc(
            "space:code",
            "inc:t1->static",
            "test:t1",
            "fn:static",
            "calls",
            IncidenceOrientation::Directed,
        ));
    store.apply_space_patch(patch).expect("apply patch");

    let spec = MaterializedReachSpec::new("test_reach", sp.clone(), 4)
        .with_relation_types(vec!["calls".to_owned()])
        .with_source_context(id("context:test"))
        .with_excluded_target_contexts(vec![id("context:test")]);
    let rows = store
        .register_materialized_reach_view(&spec)
        .expect("register view");
    assert_eq!(rows, 1);

    let conf = Confidence::new(0.95).expect("conf");
    let wm_spec = Watermark::new("spec.xry", "s1").expect("wm");
    let wm_code = Watermark::new("src/lib.rs", "c1").expect("wm");
    let recs = vec![
        LedgerEvidenceRecord::unreviewed(
            "ev:unb",
            sp.clone(),
            "xiryu",
            id("fn:unbounded"),
            EvidenceVerdict::Verified,
            VerificationScope::UnboundedProof,
            conf,
            "spec.xry",
            1,
        )
        .expect("rec")
        .with_watermarks(vec![wm_spec.clone(), wm_code.clone()]),
        LedgerEvidenceRecord::unreviewed(
            "ev:bnd",
            sp.clone(),
            "xiryu",
            id("fn:bounded"),
            EvidenceVerdict::Verified,
            VerificationScope::BoundedCheck,
            conf,
            "spec.xry",
            1,
        )
        .expect("rec")
        .with_watermarks(vec![wm_spec.clone()]),
        LedgerEvidenceRecord::unreviewed(
            "ev:cov",
            sp.clone(),
            "coverage",
            id("fn:executed"),
            EvidenceVerdict::Observed,
            VerificationScope::CoverageSnapshot,
            conf,
            "lcov.info",
            1,
        )
        .expect("rec")
        .with_observation_count(4)
        .with_watermarks(vec![wm_code.clone()]),
        LedgerEvidenceRecord::unreviewed(
            "ev:blk:proof",
            sp.clone(),
            "xiryu",
            id("fn:blocked"),
            EvidenceVerdict::Verified,
            VerificationScope::UnboundedProof,
            conf,
            "spec.xry",
            1,
        )
        .expect("rec")
        .with_watermarks(vec![wm_spec.clone()]),
        LedgerEvidenceRecord::unreviewed(
            "ev:blk:vio",
            sp.clone(),
            "xiryu",
            id("file:shared.rs"),
            EvidenceVerdict::Violated,
            VerificationScope::Unspecified,
            conf,
            "spec.xry",
            2,
        )
        .expect("rec")
        .with_watermarks(vec![wm_spec])
        .with_propagation_scopes(vec![id("scope:shared")]),
    ];
    store.upsert_evidence_batch(&recs).expect("upsert batch");
    assert_eq!(store.count_evidence(&sp).expect("count"), 5);
    let loaded = store
        .list_evidence(&sp, &EvidenceQuery::default())
        .expect("list");
    assert!(loaded
        .iter()
        .all(|r| r.review_status == ReviewStatus::Unreviewed));

    let tested = store
        .list_materialized_reach_targets(&sp, "test_reach")
        .expect("reach targets");
    let subjects: Vec<AssuranceSubject> = [
        ("fn:unbounded", vec![]),
        ("fn:bounded", vec![]),
        ("fn:executed", vec![]),
        ("fn:static", vec![]),
        ("fn:unverified", vec![]),
        ("fn:blocked", vec![id("scope:shared")]),
    ]
    .into_iter()
    .map(|(cid, scopes)| AssuranceSubject {
        cell_id: id(cid),
        label: cid.to_owned(),
        static_tested: tested.contains(&id(cid)),
        scope_ids: scopes,
    })
    .collect();
    let digests = BTreeMap::from([
        ("spec.xry".to_owned(), "s1".to_owned()),
        ("src/lib.rs".to_owned(), "c1".to_owned()),
    ]);
    let report = evaluate_assurance(
        &subjects,
        &loaded,
        &digests,
        &AssuranceEvalConfig::default(),
    );
    assert_eq!(report.entries[0].tier, AssuranceTier::UnboundedProof);
    assert_eq!(report.entries[1].tier, AssuranceTier::BoundedCheck);
    assert_eq!(report.entries[2].tier, AssuranceTier::Executed);
    assert_eq!(report.entries[3].tier, AssuranceTier::StaticTested);
    assert_eq!(report.entries[4].tier, AssuranceTier::Unverified);
    assert_eq!(report.entries[5].tier, AssuranceTier::Unverified);
    assert!(report.entries[5].violated_proof);
    assert_eq!(report.counts.violated_proofs, 1);

    assert_eq!(
        store.remove_evidence_by_kind(&sp, "coverage").expect("rm"),
        1
    );
    assert_eq!(store.count_evidence(&sp).expect("count"), 4);
}

#[test]
fn schema_v3_migrates_in_place_to_v4_preserving_data() {
    let db_path = temp_db_path("migrate_v3_v4");
    {
        let conn = rusqlite::Connection::open(&db_path).expect("open raw");
        conn.execute_batch(
            "CREATE TABLE hg_meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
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
             CREATE TABLE hg_cell_contexts (space_pk INTEGER NOT NULL, cell_pk INTEGER NOT NULL, context_id TEXT NOT NULL, PRIMARY KEY (cell_pk, context_id));
             CREATE TABLE hg_cell_boundaries (space_pk INTEGER NOT NULL, cell_pk INTEGER NOT NULL, boundary_cell_id TEXT NOT NULL, PRIMARY KEY (cell_pk, boundary_cell_id));
             CREATE TABLE hg_incidences (
                 inc_id TEXT PRIMARY KEY, space_pk INTEGER NOT NULL, from_pk INTEGER NOT NULL, to_pk INTEGER NOT NULL,
                 relation_type TEXT NOT NULL, orientation TEXT NOT NULL, weight REAL,
                 source_kind TEXT, uri_pk INTEGER, source_local_id TEXT, confidence REAL, provenance_json TEXT
             );
             CREATE TABLE hg_complexes (complex_id TEXT PRIMARY KEY, space_id TEXT NOT NULL, name TEXT NOT NULL, complex_type_json TEXT NOT NULL, max_dimension INTEGER NOT NULL, cell_ids_json TEXT NOT NULL, incidence_ids_json TEXT NOT NULL);
             CREATE TABLE hg_complex_cells (space_id TEXT NOT NULL, complex_id TEXT NOT NULL, cell_id TEXT NOT NULL, PRIMARY KEY (complex_id, cell_id));
             CREATE TABLE hg_complex_incidences (space_id TEXT NOT NULL, complex_id TEXT NOT NULL, inc_id TEXT NOT NULL, PRIMARY KEY (complex_id, inc_id));
             CREATE TABLE hg_accepted_resolutions (
                 space_id TEXT NOT NULL, resolution_key TEXT NOT NULL, from_cell_id TEXT NOT NULL, target_cell_id TEXT NOT NULL,
                 relation_type TEXT NOT NULL, confidence REAL NOT NULL, notes TEXT, review_status TEXT NOT NULL, updated_at TEXT NOT NULL,
                 PRIMARY KEY (space_id, resolution_key)
             );
             INSERT INTO hg_meta (key, value) VALUES ('hg_sqlite_schema_version', '3');
             INSERT INTO hg_spaces (space_id, name) VALUES ('space:legacy', 'Legacy');
             INSERT INTO hg_cells (cell_id, space_pk, dimension, cell_type, label, boundary_json, coboundary_json, contexts_json)
             VALUES ('cell:a', 1, 0, 'node', 'A', '[]', '[]', '[]'), ('cell:b', 1, 0, 'node', 'B', '[]', '[]', '[]');
             INSERT INTO hg_incidences (inc_id, space_pk, from_pk, to_pk, relation_type, orientation)
             VALUES ('inc:ab', 1, 1, 2, 'calls', 'directed');",
        )
        .expect("seed v3");
    }

    let mut store = SqliteSpaceStore::open(&db_path).expect("upgrade to v4");
    assert_eq!(
        store
            .get_meta("hg_sqlite_schema_version")
            .expect("meta")
            .as_deref(),
        Some("4")
    );
    let sp = id("space:legacy");
    let spec = MaterializedReachSpec::new("all_reach", sp.clone(), 3);
    assert_eq!(
        store.register_materialized_reach_view(&spec).expect("reg"),
        1
    );
    assert_eq!(
        store
            .query_materialized_reach_from(&sp, "all_reach", &id("cell:a"))
            .expect("reach"),
        vec![(id("cell:b"), 1)]
    );
    let ev = LedgerEvidenceRecord::unreviewed(
        "ev:migrated",
        sp.clone(),
        "xiryu",
        id("cell:a"),
        EvidenceVerdict::Observed,
        VerificationScope::StaticReach,
        Confidence::new(0.8).expect("conf"),
        "a.xry",
        1,
    )
    .expect("ev");
    store.upsert_evidence(&ev).expect("upsert");
    assert_eq!(
        store.get_evidence(&sp, "ev:migrated").expect("get"),
        Some(ev)
    );
    let _ = fs::remove_dir_all(db_path.parent().expect("parent"));
}

#[test]
fn mat_view_handles_clear_space_rollback_and_shortest_path_updates() {
    let mut store = SqliteSpaceStore::open_in_memory().expect("open");
    let sp = id("space:p");
    store
        .create_space(Space::new(sp.clone(), "P"))
        .expect("create");
    let spec = MaterializedReachSpec::new("v", sp.clone(), 4);
    store
        .register_materialized_reach_view(&spec)
        .expect("register");

    // Build diamond: a -> b -> c -> d and direct shortcut a -> d.
    let p = SpacePatch::new(sp.clone())
        .upsert_cell(cell("space:p", "a", &[]))
        .upsert_cell(cell("space:p", "b", &[]))
        .upsert_cell(cell("space:p", "c", &[]))
        .upsert_cell(cell("space:p", "d", &[]))
        .upsert_incidence(inc(
            "space:p",
            "e1",
            "a",
            "b",
            "r",
            IncidenceOrientation::Directed,
        ))
        .upsert_incidence(inc(
            "space:p",
            "e2",
            "b",
            "c",
            "r",
            IncidenceOrientation::Directed,
        ))
        .upsert_incidence(inc(
            "space:p",
            "e3",
            "c",
            "d",
            "r",
            IncidenceOrientation::Directed,
        ))
        .upsert_incidence(inc(
            "space:p",
            "e4",
            "a",
            "d",
            "r",
            IncidenceOrientation::Directed,
        ));
    store.apply_space_patch(p).expect("diamond");
    assert_eq!(
        store
            .query_materialized_reach_from(&sp, "v", &id("a"))
            .expect("from a"),
        vec![(id("b"), 1), (id("c"), 2), (id("d"), 1)]
    );

    // Delete shortcut e4 -> min_hops(a, d) must lengthen from 1 to 3.
    store
        .apply_space_patch(SpacePatch::new(sp.clone()).remove_incidence(id("e4")))
        .expect("rm shortcut");
    assert_eq!(
        store
            .query_materialized_reach_from(&sp, "v", &id("a"))
            .expect("from a after rm"),
        vec![(id("b"), 1), (id("c"), 2), (id("d"), 3)]
    );

    // Failing patch rolls back savepoint without corrupting hg_mat_reach.
    let bad = SpacePatch::new(sp.clone())
        .remove_incidence(id("e1"))
        .remove_cell(id("c")); // Reject policy fails because e2/e3 reference c
    assert!(store.apply_space_patch(bad).is_err());
    assert_eq!(
        store
            .query_materialized_reach_from(&sp, "v", &id("a"))
            .expect("rollback kept reach"),
        vec![(id("b"), 1), (id("c"), 2), (id("d"), 3)]
    );

    // clear_space empties rows while preserving the view spec for subsequent patches.
    store
        .with_transaction(|tx| tx.clear_space(&sp))
        .expect("clear");
    assert!(store
        .list_materialized_reach_targets(&sp, "v")
        .expect("empty")
        .is_empty());
    assert_eq!(
        store
            .list_materialized_reach_views(&sp)
            .expect("views")
            .len(),
        1
    );
    store
        .apply_space_patch(
            SpacePatch::new(sp.clone())
                .upsert_cell(cell("space:p", "x", &[]))
                .upsert_cell(cell("space:p", "y", &[]))
                .upsert_incidence(inc(
                    "space:p",
                    "xy",
                    "x",
                    "y",
                    "r",
                    IncidenceOrientation::Undirected,
                )),
        )
        .expect("repopulate");
    assert_eq!(
        store
            .query_materialized_reach_to(&sp, "v", &id("x"))
            .expect("undir"),
        vec![(id("y"), 1)]
    );
}

#[derive(Clone, Debug)]
enum Op {
    UpsertCell(usize, bool, bool),
    RemoveCell(usize),
    UpsertInc(usize, usize, usize, bool, bool),
    RemoveInc(usize),
    ClearSpace,
}

fn arb_op() -> impl Strategy<Value = Op> {
    prop_oneof![
        4 => (0usize..6, prop::bool::ANY, prop::bool::ANY).prop_map(|(n, s, e)| Op::UpsertCell(n, s, e)),
        1 => (0usize..6).prop_map(Op::RemoveCell),
        5 => (0usize..10, 0usize..6, 0usize..6, prop::bool::ANY, prop::bool::ANY)
            .prop_map(|(i, a, b, rel, undir)| Op::UpsertInc(i, a, b, rel, undir)),
        2 => (0usize..10).prop_map(Op::RemoveInc),
        1 => Just(Op::ClearSpace),
    ]
}

fn snapshot_all_reach(
    store: &SqliteSpaceStore,
    sp: &Id,
    view_id: &str,
) -> Vec<(String, String, usize)> {
    let mut rows = Vec::new();
    let mut stmt = store
        .connection()
        .prepare(
            "SELECT cs.cell_id, ct.cell_id, r.min_hops
             FROM hg_mat_reach r
             JOIN hg_cells cs ON cs.cell_pk = r.source_pk
             JOIN hg_cells ct ON ct.cell_pk = r.target_pk
             JOIN hg_spaces s ON s.space_pk = r.space_pk
             WHERE s.space_id = ?1 AND r.view_id = ?2
             ORDER BY cs.cell_id, ct.cell_id",
        )
        .expect("prepare snap");
    let iter = stmt
        .query_map(rusqlite::params![sp.as_str(), view_id], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)? as usize,
            ))
        })
        .expect("query snap");
    for item in iter {
        rows.push(item.expect("row"));
    }
    rows
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(40))]
    #[test]
    fn incremental_mat_views_match_full_rebuild_after_every_patch(
        ops in prop::collection::vec(arb_op(), 8..24)
    ) {
        let mut store = SqliteSpaceStore::open_in_memory().expect("open");
        let sp = id("space:prop");
        store.create_space(Space::new(sp.clone(), "Prop")).expect("create");
        let filtered = MaterializedReachSpec::new("filtered", sp.clone(), 3)
            .with_relation_types(vec!["calls".to_owned()])
            .with_source_context(id("ctx:src"))
            .with_excluded_target_contexts(vec![id("ctx:excl")]);
        let all = MaterializedReachSpec::new("all", sp.clone(), 3);
        store.register_materialized_reach_view(&filtered).expect("reg filtered");
        store.register_materialized_reach_view(&all).expect("reg all");

        for op in ops {
            match op {
                Op::ClearSpace => {
                    store.with_transaction(|tx| tx.clear_space(&sp)).expect("clear");
                }
                Op::UpsertCell(n, is_src, is_excl) => {
                    let mut ctxs = Vec::new();
                    if is_src { ctxs.push("ctx:src"); }
                    if is_excl { ctxs.push("ctx:excl"); }
                    let c = cell("space:prop", &format!("c:{n}"), &ctxs);
                    let _ = store.apply_space_patch(SpacePatch::new(sp.clone()).upsert_cell(c));
                }
                Op::RemoveCell(n) => {
                    let p = SpacePatch::new(sp.clone())
                        .with_dangling_policy(DanglingPolicy::Cascade)
                        .remove_cell(id(&format!("c:{n}")));
                    let _ = store.apply_space_patch(p);
                }
                Op::UpsertInc(i, a, b, is_calls, is_undir) => {
                    let rel = if is_calls { "calls" } else { "refs" };
                    let orient = if is_undir {
                        IncidenceOrientation::Undirected
                    } else {
                        IncidenceOrientation::Directed
                    };
                    let edge = inc("space:prop", &format!("i:{i}"), &format!("c:{a}"), &format!("c:{b}"), rel, orient);
                    let _ = store.apply_space_patch(SpacePatch::new(sp.clone()).upsert_incidence(edge));
                }
                Op::RemoveInc(i) => {
                    let _ = store.apply_space_patch(SpacePatch::new(sp.clone()).remove_incidence(id(&format!("i:{i}"))));
                }
            }
            for vid in ["filtered", "all"] {
                let inc_snap = snapshot_all_reach(&store, &sp, vid);
                store.rebuild_materialized_reach_view(&sp, vid).expect("rebuild");
                let reb_snap = snapshot_all_reach(&store, &sp, vid);
                prop_assert_eq!(inc_snap, reb_snap, "view {} diverged", vid);
            }
        }
    }
}
