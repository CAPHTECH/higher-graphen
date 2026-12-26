//! Integration, Schema v5 -> v6 migration, and proptest parity tests for v0.17.0:
//! `MaterializedReachSpec::exclude_target_cell_types` and shared `&self` `upsert_evidence`.

use higher_graphen_core::{Confidence, Id, ReviewStatus};
use higher_graphen_evidence::ledger::{EvidenceVerdict, LedgerEvidenceRecord, VerificationScope};
use higher_graphen_store_sqlite::{MaterializedReachSpec, SqliteSpaceStore, SQLITE_SCHEMA_VERSION};
use higher_graphen_structure::space::{
    Cell, DanglingPolicy, Incidence, IncidenceOrientation, Space, SpacePatch, SpaceWriter,
};
use proptest::prelude::*;
use std::collections::BTreeSet;
use std::fs;
use std::sync::atomic::{AtomicUsize, Ordering};

static TMP_SEQ: AtomicUsize = AtomicUsize::new(0);

fn id(raw: &str) -> Id {
    Id::new(raw).expect("valid id")
}

fn cell(space: &str, cid: &str, ctype: &str, ctxs: &[&str]) -> Cell {
    Cell {
        id: id(cid),
        space_id: id(space),
        dimension: 0,
        cell_type: ctype.to_owned(),
        label: Some(cid.to_owned()),
        provenance: None,
        boundary: Vec::new(),
        coboundary: Vec::new(),
        context_ids: ctxs.iter().map(|c| id(c)).collect(),
    }
}

fn inc(space: &str, iid: &str, from: &str, to: &str, rel: &str) -> Incidence {
    Incidence {
        id: id(iid),
        space_id: id(space),
        from_cell_id: id(from),
        to_cell_id: id(to),
        relation_type: rel.to_owned(),
        orientation: IncidenceOrientation::Directed,
        weight: None,
        provenance: None,
    }
}

fn temp_db_path(label: &str) -> std::path::PathBuf {
    let n = TMP_SEQ.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("hg_v017_{label}_{}_{}", std::process::id(), n));
    fs::create_dir_all(&dir).expect("mkdir");
    dir.join("store.db")
}

#[test]
fn schema_v5_migrates_in_place_to_v6_preserving_views_and_defaults() {
    let path = temp_db_path("migrate_v5_v6");
    {
        let conn = rusqlite::Connection::open(&path).expect("open raw");
        conn.execute_batch(
            "CREATE TABLE hg_meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
             INSERT INTO hg_meta VALUES ('hg_sqlite_schema_version', '5');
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
             CREATE TABLE hg_cell_contexts (space_pk INTEGER NOT NULL, cell_pk INTEGER NOT NULL, context_id TEXT NOT NULL, PRIMARY KEY (space_pk, cell_pk, context_id));
             CREATE TABLE hg_incidences (
                 inc_pk INTEGER PRIMARY KEY AUTOINCREMENT,
                 inc_id TEXT UNIQUE NOT NULL,
                 space_pk INTEGER NOT NULL,
                 from_pk INTEGER NOT NULL,
                 to_pk INTEGER NOT NULL,
                 relation_type TEXT NOT NULL,
                 orientation TEXT NOT NULL,
                 weight REAL,
                 uri_pk INTEGER,
                 source_kind TEXT,
                 source_local_id TEXT,
                 confidence REAL,
                 provenance_json TEXT
             );
             CREATE TABLE hg_complexes (
                 complex_id TEXT PRIMARY KEY,
                 space_id TEXT NOT NULL,
                 name TEXT NOT NULL,
                 complex_type_json TEXT NOT NULL,
                 max_dimension INTEGER NOT NULL,
                 cell_ids_json TEXT NOT NULL,
                 incidence_ids_json TEXT NOT NULL
             );
             CREATE TABLE hg_complex_cells (space_id TEXT NOT NULL, complex_id TEXT NOT NULL, cell_id TEXT NOT NULL, PRIMARY KEY (complex_id, cell_id));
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
             CREATE TABLE hg_mat_views (
                 space_pk INTEGER NOT NULL,
                 view_id TEXT NOT NULL,
                 relation_types_json TEXT NOT NULL DEFAULT '[]',
                 priority_relation_types_json TEXT NOT NULL DEFAULT '[]',
                 source_context_id TEXT,
                 source_cell_types_json TEXT NOT NULL DEFAULT '[]',
                 exclude_target_contexts_json TEXT NOT NULL DEFAULT '[]',
                 max_depth INTEGER NOT NULL,
                 max_visited_per_source INTEGER,
                 PRIMARY KEY (space_pk, view_id)
             );
             CREATE TABLE hg_mat_reach (
                 space_pk INTEGER NOT NULL,
                 view_id TEXT NOT NULL,
                 source_pk INTEGER NOT NULL,
                 target_pk INTEGER NOT NULL,
                 min_hops INTEGER NOT NULL,
                 has_priority INTEGER NOT NULL DEFAULT 1,
                 PRIMARY KEY (space_pk, view_id, source_pk, target_pk)
             );
             INSERT INTO hg_spaces(space_id, name) VALUES ('sp:1', 'Space');
             INSERT INTO hg_mat_views(space_pk, view_id, relation_types_json, max_depth) VALUES (1, 'v:legacy', '[\"calls\"]', 4);
             INSERT INTO hg_evidence(space_id, evidence_id, kind, subject_cell_id, verdict, scope, confidence, review_status, source_uri, recorded_at) VALUES ('sp:1', 'ev:1', 'xiryu', 'c:a', 'observed', 'static_reach', 0.8, 'unreviewed', 's.xry', 1);",
        )
        .expect("seed v5");
    }

    assert_eq!(SQLITE_SCHEMA_VERSION, "6");
    let store = SqliteSpaceStore::open(&path).expect("upgrade to v6");
    assert_eq!(
        store
            .get_meta("hg_sqlite_schema_version")
            .expect("meta")
            .as_deref(),
        Some("6")
    );
    let views = store
        .list_materialized_reach_views(&id("sp:1"))
        .expect("list views");
    assert_eq!(views.len(), 1);
    assert!(views[0].exclude_target_cell_types.is_empty());
    assert_eq!(store.count_evidence(&id("sp:1")).expect("count ev"), 1);
    let _ = fs::remove_dir_all(path.parent().expect("parent"));
}

#[test]
fn excluded_target_cell_types_never_consume_visit_budget_and_shared_upsert_works() {
    let mut store = SqliteSpaceStore::open_in_memory().expect("mem store");
    let sp = id("sp:v17");
    store
        .create_space(Space::new(sp.clone(), "v17"))
        .expect("space");

    let spec = MaterializedReachSpec::new("test_reach", sp.clone(), 4)
        .with_relation_types(vec!["calls".to_owned(), "possible_calls".to_owned()])
        .with_priority_relation_types(vec!["calls".to_owned()])
        .with_source_context(id("ctx:test"))
        .with_source_cell_types(vec!["code.function".to_owned()])
        .with_excluded_target_contexts(vec![id("ctx:test")])
        .with_excluded_target_cell_types(vec!["code.unresolved".to_owned()])
        .with_max_visited_per_source(2);
    store
        .register_materialized_reach_view(&spec)
        .expect("register view");

    let mut patch = SpacePatch::new(sp.clone())
        .upsert_cell(cell("sp:v17", "t:entry", "code.function", &["ctx:test"]))
        .upsert_cell(cell("sp:v17", "fn:real", "code.function", &["ctx:code"]))
        .upsert_incidence(inc("sp:v17", "e:real", "t:entry", "fn:real", "calls"));
    for i in 0..5 {
        let stub = format!("u:stub_{i}");
        patch = patch
            .upsert_cell(cell("sp:v17", &stub, "code.unresolved", &[]))
            .upsert_incidence(inc("sp:v17", &format!("e:s{i}"), "t:entry", &stub, "calls"));
    }
    store.apply_space_patch(patch).expect("apply patch");

    let reach = store
        .query_materialized_reach_from_with_priority(&sp, "test_reach", &id("t:entry"))
        .expect("reach");
    assert_eq!(reach, vec![(id("fn:real"), 1, true)]);

    // Shared `&SqliteSpaceStore` upsert_evidence without `&mut`.
    let shared: &SqliteSpaceStore = &store;
    let ev1 = LedgerEvidenceRecord::unreviewed(
        "ev:shared",
        sp.clone(),
        "xiryu",
        id("fn:real"),
        EvidenceVerdict::Observed,
        VerificationScope::StaticReach,
        Confidence::new(0.6).expect("conf"),
        "a.xry",
        10,
    )
    .expect("ev1");
    shared.upsert_evidence(&ev1).expect("shared upsert 1");
    let ev2 = LedgerEvidenceRecord::unreviewed(
        "ev:shared",
        sp.clone(),
        "xiryu",
        id("fn:real"),
        EvidenceVerdict::Verified,
        VerificationScope::BoundedCheck,
        Confidence::new(0.95).expect("conf"),
        "a.xry",
        20,
    )
    .expect("ev2");
    shared.upsert_evidence(&ev2).expect("shared upsert 2");
    let fetched = shared
        .get_evidence(&sp, "ev:shared")
        .expect("get ev")
        .expect("present");
    assert_eq!(fetched.verdict, EvidenceVerdict::Verified);
    assert_eq!(fetched.review_status, ReviewStatus::Unreviewed);
    assert_eq!(fetched.recorded_at, 20);
}

#[derive(Clone, Debug)]
enum Op {
    ToggleEdge(usize, usize, bool),
    ToggleStub(usize),
}

fn ops_strategy() -> impl Strategy<Value = Vec<Op>> {
    prop::collection::vec(
        prop_oneof![
            (0usize..5, 0usize..5, any::<bool>()).prop_map(|(u, v, p)| Op::ToggleEdge(u, v, p)),
            (1usize..5).prop_map(Op::ToggleStub),
        ],
        1..18,
    )
}

fn reach_snapshot(
    store: &SqliteSpaceStore,
    sp: &Id,
    view_id: &str,
) -> BTreeSet<(Id, Id, usize, bool)> {
    let mut out = BTreeSet::new();
    for i in 0..5 {
        let src = id(&format!("n:{i}"));
        for (tgt, hops, prio) in store
            .query_materialized_reach_from_with_priority(sp, view_id, &src)
            .expect("query")
        {
            out.insert((src.clone(), tgt, hops, prio));
        }
    }
    out
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(32))]
    #[test]
    fn incremental_type_exclusion_matches_rebuild(ops in ops_strategy()) {
        let mut store = SqliteSpaceStore::open_in_memory().expect("open");
        let sp = id("sp:pbt");
        store.create_space(Space::new(sp.clone(), "pbt")).expect("space");
        let spec = MaterializedReachSpec::new("v:pbt", sp.clone(), 4)
            .with_relation_types(vec!["calls".to_owned(), "possible_calls".to_owned()])
            .with_priority_relation_types(vec!["calls".to_owned()])
            .with_source_context(id("ctx:test"))
            .with_source_cell_types(vec!["code.function".to_owned()])
            .with_excluded_target_contexts(vec![id("ctx:test")])
            .with_excluded_target_cell_types(vec!["code.unresolved".to_owned()])
            .with_max_visited_per_source(3);
        store.register_materialized_reach_view(&spec).expect("reg");

        let mut init = SpacePatch::new(sp.clone()).with_dangling_policy(DanglingPolicy::Cascade);
        let mut is_stub = [false; 5];
        for i in 0..5 {
            let ctxs: &[&str] = if i == 0 { &["ctx:test"] } else { &["ctx:code"] };
            init = init.upsert_cell(cell("sp:pbt", &format!("n:{i}"), "code.function", ctxs));
        }
        store.apply_space_patch(init).expect("init");
        let mut edges = BTreeSet::new();

        for op in ops {
            let mut p = SpacePatch::new(sp.clone()).with_dangling_policy(DanglingPolicy::Cascade);
            match op {
                Op::ToggleEdge(u, v, prio) if u != v => {
                    let key = (u, v, prio);
                    let iid = format!("e:{u}_{v}_{}", u8::from(prio));
                    if edges.remove(&key) {
                        p = p.remove_incidence(id(&iid));
                    } else {
                        edges.insert(key);
                        let rel = if prio { "calls" } else { "possible_calls" };
                        p = p.upsert_incidence(inc("sp:pbt", &iid, &format!("n:{u}"), &format!("n:{v}"), rel));
                    }
                }
                Op::ToggleStub(i) => {
                    is_stub[i] = !is_stub[i];
                    let ctype = if is_stub[i] { "code.unresolved" } else { "code.function" };
                    p = p.upsert_cell(cell("sp:pbt", &format!("n:{i}"), ctype, &["ctx:code"]));
                }
                _ => continue,
            }
            store.apply_space_patch(p).expect("step");
            let inc_snap = reach_snapshot(&store, &sp, "v:pbt");
            store.rebuild_materialized_reach_view(&sp, "v:pbt").expect("rebuild");
            let full_snap = reach_snapshot(&store, &sp, "v:pbt");
            prop_assert_eq!(&inc_snap, &full_snap);
            for (_, tgt, _, _) in &full_snap {
                let idx: usize = tgt.as_str().strip_prefix("n:").expect("n:").parse().expect("idx");
                prop_assert!(!is_stub[idx]);
            }
        }
    }
}
