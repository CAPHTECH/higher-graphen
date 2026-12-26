//! Integration, Schema v4 -> v5 migration, and proptest parity tests for v0.16.0:
//! priority-aware bounded `hg_mat_views`, persistent `hg_morphisms`,
//! `detect_functorial_drift`, and `extract_k_hop_store_in`.

use higher_graphen_core::{Confidence, Id, Provenance, ReviewStatus, SourceKind, SourceRef};
use higher_graphen_reasoning::correspondence::{detect_functorial_drift, DriftDirection};
use higher_graphen_store_sqlite::{MaterializedReachSpec, SqliteSpaceStore, SQLITE_SCHEMA_VERSION};
use higher_graphen_structure::morphism::{Morphism, MorphismType};
use higher_graphen_structure::space::{
    extract_k_hop_store_in, Cell, DanglingPolicy, Incidence, IncidenceOrientation, Space,
    SpacePatch, SpaceWriter, SubgraphExtractInput, TraversalDirection,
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

fn inc(space: &str, iid: &str, from: &str, to: &str, rel: &str, undir: bool) -> Incidence {
    Incidence {
        id: id(iid),
        space_id: id(space),
        from_cell_id: id(from),
        to_cell_id: id(to),
        relation_type: rel.to_owned(),
        orientation: if undir {
            IncidenceOrientation::Undirected
        } else {
            IncidenceOrientation::Directed
        },
        weight: None,
        provenance: None,
    }
}

fn mk_prov() -> Provenance {
    Provenance::new(
        SourceRef::new(SourceKind::Human),
        Confidence::new(1.0).expect("conf"),
    )
    .with_review_status(ReviewStatus::Accepted)
}

fn mk_morphism(mid: &str, src: &str, tgt: &str, name: &str) -> Morphism {
    Morphism {
        id: id(mid),
        source_space_id: id(src),
        target_space_id: id(tgt),
        name: name.to_owned(),
        morphism_type: MorphismType::Refinement,
        cell_mapping: std::collections::BTreeMap::new(),
        relation_mapping: std::collections::BTreeMap::new(),
        preserved_invariant_ids: Vec::new(),
        lost_structure: Vec::new(),
        distortion: Vec::new(),
        composable_with: Vec::new(),
        provenance: mk_prov(),
    }
}

fn temp_db_path(label: &str) -> std::path::PathBuf {
    let n = TMP_SEQ.fetch_add(1, Ordering::SeqCst);
    let dir =
        std::env::temp_dir().join(format!("hg_sqlite_v016_{label}_{}_{n}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("mkdir");
    dir.join("space.db")
}

#[test]
fn schema_v4_migrates_in_place_to_v5_preserving_views_and_adding_morphisms() {
    let db_path = temp_db_path("migrate_v4_v5");
    {
        let conn = rusqlite::Connection::open(&db_path).expect("open raw");
        conn.execute_batch(
            "CREATE TABLE hg_meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
             CREATE TABLE hg_spaces (space_pk INTEGER PRIMARY KEY AUTOINCREMENT, space_id TEXT UNIQUE NOT NULL, name TEXT NOT NULL, description TEXT, space_only_contexts_json TEXT NOT NULL DEFAULT '[]', has_undirected INTEGER NOT NULL DEFAULT 0);
             CREATE TABLE hg_uris (uri_pk INTEGER PRIMARY KEY AUTOINCREMENT, uri TEXT UNIQUE NOT NULL);
             CREATE TABLE hg_cells (cell_pk INTEGER PRIMARY KEY AUTOINCREMENT, cell_id TEXT UNIQUE NOT NULL, space_pk INTEGER NOT NULL, dimension INTEGER NOT NULL, cell_type TEXT NOT NULL, label TEXT, source_kind TEXT, uri_pk INTEGER, source_local_id TEXT, confidence REAL, provenance_json TEXT, boundary_json TEXT NOT NULL, coboundary_json TEXT NOT NULL, contexts_json TEXT NOT NULL);
             CREATE TABLE hg_cell_contexts (space_pk INTEGER NOT NULL, cell_pk INTEGER NOT NULL, context_id TEXT NOT NULL, PRIMARY KEY (cell_pk, context_id));
             CREATE TABLE hg_cell_boundaries (space_pk INTEGER NOT NULL, cell_pk INTEGER NOT NULL, boundary_cell_id TEXT NOT NULL, PRIMARY KEY (cell_pk, boundary_cell_id));
             CREATE TABLE hg_incidences (inc_id TEXT PRIMARY KEY, space_pk INTEGER NOT NULL, from_pk INTEGER NOT NULL, to_pk INTEGER NOT NULL, relation_type TEXT NOT NULL, orientation TEXT NOT NULL, weight REAL, source_kind TEXT, uri_pk INTEGER, source_local_id TEXT, confidence REAL, provenance_json TEXT);
             CREATE TABLE hg_complexes (complex_id TEXT PRIMARY KEY, space_id TEXT NOT NULL, name TEXT NOT NULL, complex_type_json TEXT NOT NULL, max_dimension INTEGER NOT NULL, cell_ids_json TEXT NOT NULL, incidence_ids_json TEXT NOT NULL);
             CREATE TABLE hg_complex_cells (space_id TEXT NOT NULL, complex_id TEXT NOT NULL, cell_id TEXT NOT NULL, PRIMARY KEY (complex_id, cell_id));
             CREATE TABLE hg_complex_incidences (space_id TEXT NOT NULL, complex_id TEXT NOT NULL, inc_id TEXT NOT NULL, PRIMARY KEY (complex_id, inc_id));
             CREATE TABLE hg_accepted_resolutions (space_id TEXT NOT NULL, resolution_key TEXT NOT NULL, from_cell_id TEXT NOT NULL, target_cell_id TEXT NOT NULL, relation_type TEXT NOT NULL, confidence REAL NOT NULL, notes TEXT, review_status TEXT NOT NULL, updated_at TEXT NOT NULL, PRIMARY KEY (space_id, resolution_key));
             CREATE TABLE hg_evidence (space_id TEXT NOT NULL, evidence_id TEXT NOT NULL, kind TEXT NOT NULL, subject_cell_id TEXT NOT NULL, target_cell_id TEXT, verdict TEXT NOT NULL, scope TEXT NOT NULL, confidence REAL NOT NULL, observation_count INTEGER, review_status TEXT NOT NULL, source_uri TEXT NOT NULL, recorded_at INTEGER NOT NULL, watermarks_json TEXT NOT NULL DEFAULT '[]', propagation_scopes_json TEXT NOT NULL DEFAULT '[]', witness_json TEXT, PRIMARY KEY (space_id, evidence_id));
             CREATE TABLE hg_mat_views (space_pk INTEGER NOT NULL, view_id TEXT NOT NULL, relation_types_json TEXT NOT NULL DEFAULT '[]', source_context_id TEXT, exclude_target_contexts_json TEXT NOT NULL DEFAULT '[]', max_depth INTEGER NOT NULL, PRIMARY KEY (space_pk, view_id));
             CREATE TABLE hg_mat_reach (space_pk INTEGER NOT NULL, view_id TEXT NOT NULL, source_pk INTEGER NOT NULL, target_pk INTEGER NOT NULL, min_hops INTEGER NOT NULL, PRIMARY KEY (space_pk, view_id, source_pk, target_pk));
             INSERT INTO hg_meta VALUES ('hg_sqlite_schema_version', '4');
             INSERT INTO hg_spaces (space_id, name) VALUES ('space:spec', 'Spec'), ('space:code', 'Code');
             INSERT INTO hg_cells (cell_id, space_pk, dimension, cell_type, boundary_json, coboundary_json, contexts_json)
             VALUES ('c:1', 2, 0, 'fn', '[]', '[]', '[]'), ('c:2', 2, 0, 'fn', '[]', '[]', '[]');
             INSERT INTO hg_incidences (inc_id, space_pk, from_pk, to_pk, relation_type, orientation)
             VALUES ('i:12', 2, 1, 2, 'calls', 'directed');
             INSERT INTO hg_mat_views VALUES (2, 'legacy_v', '[]', NULL, '[]', 2);
             INSERT INTO hg_mat_reach VALUES (2, 'legacy_v', 1, 2, 1);",
        )
        .expect("seed v4");
    }

    let mut store = SqliteSpaceStore::open(&db_path).expect("upgrade");
    assert_eq!(SQLITE_SCHEMA_VERSION, "6");
    assert_eq!(
        store
            .get_meta("hg_sqlite_schema_version")
            .expect("meta")
            .as_deref(),
        Some("6")
    );
    assert_eq!(
        store
            .query_materialized_reach_from_with_priority(&id("space:code"), "legacy_v", &id("c:1"))
            .expect("legacy reach"),
        vec![(id("c:2"), 1, true)]
    );
    let mut m = mk_morphism("m:sc", "space:spec", "space:code", "Spec to Code");
    m.cell_mapping.insert(id("s:1"), id("c:1"));
    store.upsert_morphism(&m).expect("upsert morphism");
    assert_eq!(store.get_morphism(&id("m:sc")).expect("get"), Some(m));
    let _ = fs::remove_dir_all(db_path.parent().expect("parent"));
}

#[test]
fn priority_bounded_mat_view_and_morphisms_with_extract_store() {
    let mut store = SqliteSpaceStore::open_in_memory().expect("open");
    let sp_spec = id("space:spec");
    let sp_code = id("space:code");
    store
        .create_space(Space::new(sp_spec.clone(), "Spec"))
        .expect("spec");
    store
        .create_space(Space::new(sp_code.clone(), "Code"))
        .expect("code");

    let spec = MaterializedReachSpec::new("test_reach", sp_code.clone(), 4)
        .with_relation_types(vec!["calls".to_owned(), "possible_calls".to_owned()])
        .with_priority_relation_types(vec!["calls".to_owned()])
        .with_source_context(id("ctx:test"))
        .with_source_cell_types(vec!["code.function".to_owned()])
        .with_excluded_target_contexts(vec![id("ctx:test")])
        .with_max_visited_per_source(16);
    store.register_materialized_reach_view(&spec).expect("reg");

    let patch = SpacePatch::new(sp_code.clone())
        .upsert_cell(cell("space:code", "t:1", "code.function", &["ctx:test"]))
        .upsert_cell(cell("space:code", "t:file", "code.file", &["ctx:test"]))
        .upsert_cell(cell("space:code", "f:a", "code.function", &["ctx:code"]))
        .upsert_cell(cell("space:code", "f:b", "code.function", &["ctx:code"]))
        .upsert_cell(cell("space:code", "f:c", "code.function", &["ctx:code"]))
        .upsert_incidence(inc(
            "space:code",
            "e:pos",
            "t:1",
            "f:b",
            "possible_calls",
            false,
        ))
        .upsert_incidence(inc("space:code", "e:def1", "t:1", "f:a", "calls", false))
        .upsert_incidence(inc("space:code", "e:def2", "f:a", "f:b", "calls", false))
        .upsert_incidence(inc("space:code", "e:file", "t:file", "f:c", "calls", false));
    store.apply_space_patch(patch).expect("apply");

    // f:b has a 1-hop possible_calls edge AND a 2-hop definite calls path -> min_hops=1, has_priority=true.
    let reached = store
        .query_materialized_reach_from_with_priority(&sp_code, "test_reach", &id("t:1"))
        .expect("reach");
    assert_eq!(reached, vec![(id("f:a"), 1, true), (id("f:b"), 1, true)]);
    // t:file is excluded by source_cell_types!
    assert!(store
        .query_materialized_reach_from_with_priority(&sp_code, "test_reach", &id("t:file"))
        .expect("file reach")
        .is_empty());

    // Delete e:def2 -> f:b stays reachable at 1 hop, but loses priority!
    store
        .apply_space_patch(SpacePatch::new(sp_code.clone()).remove_incidence(id("e:def2")))
        .expect("rm def2");
    let after = store
        .query_materialized_reach_from_with_priority(&sp_code, "test_reach", &id("t:1"))
        .expect("after");
    assert_eq!(after, vec![(id("f:a"), 1, true), (id("f:b"), 1, false)]);

    // Bounded extraction from SqliteSpaceStore.
    let ext = extract_k_hop_store_in(
        &store,
        &SubgraphExtractInput::new(sp_code.clone())
            .with_seed_cell_ids([id("t:1")])
            .in_direction(TraversalDirection::Outgoing)
            .with_max_depth(1)
            .with_max_cells(10),
    )
    .expect("extract");
    assert_eq!(ext.admitted_cell_ids, vec![id("f:a"), id("f:b"), id("t:1")]);

    // Persistent hg_morphisms + detect_functorial_drift.
    let mut m = mk_morphism("morph:1", sp_spec.as_str(), sp_code.as_str(), "Contract");
    m.cell_mapping.insert(id("s:a"), id("f:a"));
    store.upsert_morphism(&m).expect("upsert");
    let loaded = store
        .list_morphisms(Some(&sp_spec), Some(&sp_code))
        .expect("list");
    assert_eq!(loaded.len(), 1);
    let prov = mk_prov();
    let drift = detect_functorial_drift(
        &loaded[0],
        &BTreeSet::new(),
        &BTreeSet::from([id("f:a")]),
        &prov,
    )
    .expect("drift");
    assert!(!drift.commutative);
    assert_eq!(drift.findings[0].direction, DriftDirection::TargetOnly);
    assert_eq!(
        drift.obstructions[0].provenance.review_status,
        ReviewStatus::Unreviewed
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
        4 => (0usize..6, prop::bool::ANY, prop::bool::ANY).prop_map(|(n, s, t)| Op::UpsertCell(n, s, t)),
        1 => (0usize..6).prop_map(Op::RemoveCell),
        5 => (0usize..10, 0usize..6, 0usize..6, prop::bool::ANY, prop::bool::ANY)
            .prop_map(|(i, a, b, is_def, undir)| Op::UpsertInc(i, a, b, is_def, undir)),
        2 => (0usize..10).prop_map(Op::RemoveInc),
        1 => Just(Op::ClearSpace),
    ]
}

fn snap_prio(store: &SqliteSpaceStore, sp: &Id, vid: &str) -> Vec<(String, String, usize, bool)> {
    let mut rows = Vec::new();
    let mut stmt = store
        .connection()
        .prepare(
            "SELECT cs.cell_id, ct.cell_id, r.min_hops, r.has_priority
             FROM hg_mat_reach r
             JOIN hg_cells cs ON cs.cell_pk = r.source_pk
             JOIN hg_cells ct ON ct.cell_pk = r.target_pk
             JOIN hg_spaces s ON s.space_pk = r.space_pk
             WHERE s.space_id = ?1 AND r.view_id = ?2
             ORDER BY cs.cell_id, ct.cell_id",
        )
        .expect("prep");
    let iter = stmt
        .query_map(rusqlite::params![sp.as_str(), vid], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)? as usize,
                r.get::<_, i64>(3)? != 0,
            ))
        })
        .expect("query");
    for item in iter {
        rows.push(item.expect("row"));
    }
    rows
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(40))]
    #[test]
    fn priority_bounded_mat_views_match_full_rebuild_after_every_patch(
        ops in prop::collection::vec(arb_op(), 8..24)
    ) {
        let mut store = SqliteSpaceStore::open_in_memory().expect("open");
        let sp = id("space:p");
        store.create_space(Space::new(sp.clone(), "P")).expect("create");
        let spec = MaterializedReachSpec::new("prio", sp.clone(), 3)
            .with_relation_types(vec!["calls".to_owned(), "possible_calls".to_owned()])
            .with_priority_relation_types(vec!["calls".to_owned()])
            .with_source_context(id("ctx:src"))
            .with_source_cell_types(vec!["fn".to_owned()])
            .with_max_visited_per_source(4);
        store.register_materialized_reach_view(&spec).expect("reg");

        for op in ops {
            match op {
                Op::ClearSpace => {
                    store.with_transaction(|tx| tx.clear_space(&sp)).expect("clear");
                }
                Op::UpsertCell(n, is_src, is_fn) => {
                    let ctxs: &[&str] = if is_src { &["ctx:src"] } else { &[] };
                    let ty = if is_fn { "fn" } else { "file" };
                    let _ = store.apply_space_patch(SpacePatch::new(sp.clone()).upsert_cell(cell("space:p", &format!("c:{n}"), ty, ctxs)));
                }
                Op::RemoveCell(n) => {
                    let p = SpacePatch::new(sp.clone())
                        .with_dangling_policy(DanglingPolicy::Cascade)
                        .remove_cell(id(&format!("c:{n}")));
                    let _ = store.apply_space_patch(p);
                }
                Op::UpsertInc(i, a, b, is_def, undir) => {
                    let rel = if is_def { "calls" } else { "possible_calls" };
                    let _ = store.apply_space_patch(SpacePatch::new(sp.clone()).upsert_incidence(inc("space:p", &format!("i:{i}"), &format!("c:{a}"), &format!("c:{b}"), rel, undir)));
                }
                Op::RemoveInc(i) => {
                    let _ = store.apply_space_patch(SpacePatch::new(sp.clone()).remove_incidence(id(&format!("i:{i}"))));
                }
            }
            let inc_snap = snap_prio(&store, &sp, "prio");
            store.rebuild_materialized_reach_view(&sp, "prio").expect("rebuild");
            let reb_snap = snap_prio(&store, &sp, "prio");
            prop_assert_eq!(inc_snap, reb_snap);
        }
    }
}
