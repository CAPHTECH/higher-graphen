//! Parity tests verifying `SqliteSpaceStore` matches `InMemorySpaceStore`
//! across patches, queries, traversals, analytics, model checking, and snapshots.

use higher_graphen_core::{Confidence, Id, Provenance, ReviewStatus, SourceKind, SourceRef};
use higher_graphen_reasoning::model_checking::{
    AlwaysBeforeQuery, DeadEndQuery, ModelChecker, ModelCheckingOptions, ModelCheckingQuery,
    RequiredEventQuery, SafetyStatus, TemporalCheckStatus,
};
use higher_graphen_store_sqlite::{AcceptedResolution, SqliteSpaceStore, SQLITE_SCHEMA_VERSION};
use higher_graphen_structure::space::{
    analyze_graph_in, find_simple_cycles_in, matches_path_pattern_in, reachable_in, walk_paths_in,
    Cell, CellPattern, CellQuery, Complex, ComplexType, CycleSearchOptions, DanglingPolicy,
    GraphAnalyticsInput, InMemorySpaceStore, Incidence, IncidenceOrientation, IncidenceQuery,
    PathPattern, PathPatternSegment, ReachabilityQuery, Space, SpacePatch, SpaceReader,
    SpaceWriter, TraversalDirection, TraversalOptions,
};
use std::time::{SystemTime, UNIX_EPOCH};

fn id(raw: &str) -> Id {
    Id::new(raw).expect("valid id")
}

fn prov(uri: &str) -> Provenance {
    Provenance::new(
        SourceRef::new(SourceKind::Document)
            .with_uri(uri)
            .expect("uri"),
        Confidence::new(0.9).expect("conf"),
    )
}

fn sample_patch() -> SpacePatch {
    let s = id("space:main");
    let v0 = Cell::new(id("v0"), s.clone(), 0, "node")
        .with_label("start")
        .with_context(id("ctx:a"))
        .with_provenance(prov("origin:1"));
    let v1 = Cell::new(id("v1"), s.clone(), 0, "node")
        .with_label("guard")
        .with_context(id("ctx:a"))
        .with_provenance(prov("origin:1"));
    let v2 = Cell::new(id("v2"), s.clone(), 0, "node")
        .with_label("sink")
        .with_context(id("ctx:b"))
        .with_provenance(prov("origin:2"));
    let v3 = Cell::new(id("v3"), s.clone(), 0, "node")
        .with_label("cycle")
        .with_context(id("ctx:b"))
        .with_provenance(prov("origin:2"));
    let e0 = Cell::new(id("e0"), s.clone(), 1, "edge")
        .with_boundary_cell(id("v0"))
        .with_boundary_cell(id("v1"));
    let mut cx = Complex::new(id("cx:1"), s.clone(), "core", ComplexType::CellComplex);
    cx.cell_ids = vec![id("v0"), id("v1"), id("e0")];
    cx.incidence_ids = vec![id("i0")];
    SpacePatch::new(s.clone())
        .upsert_cell(v0)
        .upsert_cell(v1)
        .upsert_cell(v2)
        .upsert_cell(v3)
        .upsert_cell(e0)
        .upsert_incidence(
            Incidence::new(
                id("i0"),
                s.clone(),
                id("v0"),
                id("v1"),
                "step",
                IncidenceOrientation::Directed,
            )
            .with_weight(1.5)
            .with_provenance(prov("origin:1")),
        )
        .upsert_incidence(
            Incidence::new(
                id("i1"),
                s.clone(),
                id("v1"),
                id("v2"),
                "step",
                IncidenceOrientation::Directed,
            )
            .with_provenance(prov("origin:2")),
        )
        .upsert_incidence(
            Incidence::new(
                id("i2"),
                s.clone(),
                id("v2"),
                id("v3"),
                "loop",
                IncidenceOrientation::Directed,
            )
            .with_provenance(prov("origin:2")),
        )
        .upsert_incidence(
            Incidence::new(
                id("i3"),
                s.clone(),
                id("v3"),
                id("v1"),
                "loop",
                IncidenceOrientation::Directed,
            )
            .with_provenance(prov("origin:2")),
        )
        .upsert_incidence(
            Incidence::new(
                id("iu"),
                s,
                id("v0"),
                id("v3"),
                "link",
                IncidenceOrientation::Undirected,
            )
            .with_provenance(prov("origin:1")),
        )
        .upsert_complex(cx)
}

#[test]
fn patch_receipt_snapshot_and_cascade_match_in_memory() {
    let mut mem = InMemorySpaceStore::new();
    let mut sql = SqliteSpaceStore::open_in_memory().expect("sqlite open");
    let mut space = Space::new(id("space:main"), "Main");
    space.context_ids.push(id("ctx:space-only"));
    mem.create_space(space.clone()).expect("mem space");
    sql.create_space(space).expect("sql space");

    let patch = sample_patch();
    let r_mem = mem.apply_space_patch(patch.clone()).expect("mem patch");
    let r_sql = sql.apply_space_patch(patch).expect("sql patch");
    assert_eq!(r_mem, r_sql);
    assert_eq!(
        mem.export_snapshot().unwrap(),
        sql.export_snapshot().unwrap()
    );

    // Reject removal of referenced cell leaves both stores identical and unmodified.
    let bad = SpacePatch::new(id("space:main"))
        .with_dangling_policy(DanglingPolicy::Reject)
        .remove_cell(id("v0"));
    assert!(mem.apply_space_patch(bad.clone()).is_err());
    assert!(sql.apply_space_patch(bad).is_err());
    assert_eq!(
        mem.export_snapshot().unwrap(),
        sql.export_snapshot().unwrap()
    );

    // Replace origin helper matches identically.
    let new_v2 = Cell::new(id("v2"), id("space:main"), 0, "node")
        .with_label("sink-v2")
        .with_context(id("ctx:b"))
        .with_provenance(prov("origin:2"));
    let rep_mem = mem
        .build_replace_origin_patch(
            id("space:main"),
            "origin:2",
            vec![new_v2.clone()],
            Vec::new(),
            DanglingPolicy::Reject,
        )
        .expect("mem replace");
    let rep_sql = sql
        .build_replace_origin_patch(
            id("space:main"),
            "origin:2",
            vec![new_v2],
            Vec::new(),
            DanglingPolicy::Reject,
        )
        .expect("sql replace");
    assert_eq!(rep_mem, rep_sql);

    // Cascade removal of v0 removes coface e0, incident edges, and updates complex max_dimension.
    let cas = SpacePatch::new(id("space:main"))
        .with_dangling_policy(DanglingPolicy::Cascade)
        .remove_cell(id("v0"));
    let cr_mem = mem.apply_space_patch(cas.clone()).expect("mem cascade");
    let cr_sql = sql.apply_space_patch(cas).expect("sql cascade");
    assert_eq!(cr_mem, cr_sql);
    assert_eq!(
        mem.export_snapshot().unwrap(),
        sql.export_snapshot().unwrap()
    );
    assert!(sql
        .get_space(&id("space:main"))
        .unwrap()
        .unwrap()
        .context_ids
        .contains(&id("ctx:space-only")));
}

#[test]
fn queries_traversal_analytics_and_model_checker_match_in_memory() {
    let mut mem = InMemorySpaceStore::new();
    let mut sql = SqliteSpaceStore::open_in_memory().expect("sqlite open");
    mem.create_space(Space::new(id("space:main"), "Main"))
        .unwrap();
    sql.create_space(Space::new(id("space:main"), "Main"))
        .unwrap();
    mem.apply_space_patch(sample_patch()).unwrap();
    sql.apply_space_patch(sample_patch()).unwrap();

    // Queries
    let cq = CellQuery::new()
        .in_space(id("space:main"))
        .in_context(id("ctx:a"))
        .with_source_uri("origin:1");
    assert_eq!(
        mem.query_cells_view(&cq).unwrap(),
        sql.query_cells_view(&cq).unwrap()
    );
    let iq = IncidenceQuery::new()
        .in_space(id("space:main"))
        .of_relation_type("loop");
    assert_eq!(
        mem.query_incidences_view(&iq).unwrap(),
        sql.query_incidences_view(&iq).unwrap()
    );

    // Directed & undirected incident_edges
    for dir in [
        TraversalDirection::Outgoing,
        TraversalDirection::Incoming,
        TraversalDirection::Both,
    ] {
        assert_eq!(
            mem.incident_edges(&id("space:main"), &id("v0"), dir, &[])
                .unwrap(),
            sql.incident_edges(&id("space:main"), &id("v0"), dir, &[])
                .unwrap()
        );
    }

    // Traversal
    let rq = ReachabilityQuery::new(id("space:main"), id("v0"), id("v2"))
        .with_options(TraversalOptions::new().with_relation_type("step"));
    assert_eq!(
        reachable_in(&mem, &rq).unwrap(),
        reachable_in(&sql, &rq).unwrap()
    );
    assert_eq!(
        walk_paths_in(&mem, &rq).unwrap(),
        walk_paths_in(&sql, &rq).unwrap()
    );

    let cyc = CycleSearchOptions::new().with_max_cycles(10);
    assert_eq!(
        find_simple_cycles_in(&mem, &id("space:main"), &cyc).unwrap(),
        find_simple_cycles_in(&sql, &id("space:main"), &cyc).unwrap()
    );

    let pat = PathPattern::new(id("space:main"), CellPattern::by_id(id("v0")))
        .then(PathPatternSegment::new(CellPattern::any()).with_relation_type("step"))
        .then(PathPatternSegment::new(CellPattern::any()).with_relation_type("step"));
    assert_eq!(
        matches_path_pattern_in(&mem, &pat).unwrap(),
        matches_path_pattern_in(&sql, &pat).unwrap()
    );

    // Analytics
    let ai = GraphAnalyticsInput::new(id("space:main"))
        .with_seed_cell_ids([id("v0")])
        .in_direction(TraversalDirection::Outgoing);
    assert_eq!(
        analyze_graph_in(&mem, &ai).unwrap(),
        analyze_graph_in(&sql, &ai).unwrap()
    );

    // ModelChecker
    let mc_q = ModelCheckingQuery::new(id("space:main"), [id("v0")], [id("v2")])
        .with_options(ModelCheckingOptions::new().with_relation_type("step"));
    let mc_mem = ModelChecker::new(&mem).check(&mc_q).unwrap();
    let mc_sql = ModelChecker::new(&sql).check(&mc_q).unwrap();
    assert_eq!(mc_mem, mc_sql);
    assert_eq!(mc_sql.status, SafetyStatus::Unsafe);

    let ab_q = AlwaysBeforeQuery::new(id("space:main"), [id("v0")], [id("v1")], [id("v2")])
        .with_options(ModelCheckingOptions::new().with_relation_type("step"));
    assert_eq!(
        ModelChecker::new(&mem).check_always_before(&ab_q).unwrap(),
        ModelChecker::new(&sql).check_always_before(&ab_q).unwrap()
    );
    assert_eq!(
        ModelChecker::new(&sql)
            .check_always_before(&ab_q)
            .unwrap()
            .status,
        TemporalCheckStatus::Satisfied
    );

    let req_q = RequiredEventQuery::new(id("space:main"), [id("v0")], ["loop".to_owned()]);
    assert_eq!(
        ModelChecker::new(&mem)
            .check_required_event(&req_q)
            .unwrap(),
        ModelChecker::new(&sql)
            .check_required_event(&req_q)
            .unwrap()
    );

    let de_q = DeadEndQuery::new(id("space:main"), [id("v0")], [id("v2")]);
    assert_eq!(
        ModelChecker::new(&mem).check_dead_ends(&de_q).unwrap(),
        ModelChecker::new(&sql).check_dead_ends(&de_q).unwrap()
    );
}

#[test]
fn colocated_transaction_rollback_and_vacuum_snapshot() {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let base = std::env::temp_dir().join(format!("hg_sqlite_test_{nanos}"));
    let main_db = base.join("main.db");
    let snap_db = base.join("snap.db");

    let mut store = SqliteSpaceStore::open(&main_db).expect("open main db");
    store
        .connection()
        .execute(
            "CREATE TABLE app_sidecar (cell_id TEXT PRIMARY KEY, payload TEXT NOT NULL)",
            [],
        )
        .expect("create sidecar");
    store.create_space(Space::new(id("s1"), "S1")).unwrap();

    // Failing closure rolls back BOTH hg_cells and app_sidecar atomically.
    let res: higher_graphen_core::Result<()> = store.with_transaction(|tx| {
        tx.apply_space_patch(SpacePatch::new(id("s1")).upsert_cell(Cell::new(
            id("c1"),
            id("s1"),
            0,
            "node",
        )))?;
        tx.connection()
            .execute(
                "INSERT INTO app_sidecar (cell_id, payload) VALUES ('c1', 'hello')",
                [],
            )
            .unwrap();
        Err(higher_graphen_core::CoreError::storage_failure(
            "test",
            "simulated abort",
        ))
    });
    assert!(res.is_err());
    assert!(store.get_cell(&id("c1")).unwrap().is_none());
    let sidecar_count: i64 = store
        .connection()
        .query_row("SELECT COUNT(*) FROM app_sidecar", [], |r| r.get(0))
        .unwrap();
    assert_eq!(sidecar_count, 0);

    // Commit both and snapshot with live WAL open.
    store
        .with_transaction(|tx| {
            tx.apply_space_patch(SpacePatch::new(id("s1")).upsert_cell(Cell::new(
                id("c1"),
                id("s1"),
                0,
                "node",
            )))?;
            tx.connection()
                .execute(
                    "INSERT INTO app_sidecar (cell_id, payload) VALUES ('c1', 'ok')",
                    [],
                )
                .unwrap();
            tx.set_meta("app_version", "1")
        })
        .expect("commit");
    store.vacuum_into(&snap_db).expect("vacuum_into");

    let snap = SqliteSpaceStore::open(&snap_db).expect("open snap");
    assert!(snap.get_cell(&id("c1")).unwrap().is_some());
    assert_eq!(snap.get_meta("app_version").unwrap().as_deref(), Some("1"));

    let _ = std::fs::remove_dir_all(base);
}

#[test]
fn provenance_json_omission_and_lossless_roundtrip_parity() {
    let mut mem = InMemorySpaceStore::new();
    let mut sql = SqliteSpaceStore::open_in_memory().expect("open");
    let s = id("space:prov");
    mem.create_space(Space::new(s.clone(), "Prov")).unwrap();
    sql.create_space(Space::new(s.clone(), "Prov")).unwrap();

    let std_doc = Provenance::new(
        SourceRef::new(SourceKind::Document)
            .with_uri("origin:doc-1")
            .unwrap()
            .with_source_local_id("loc:10")
            .unwrap(),
        Confidence::new(0.875).unwrap(),
    );
    let std_ai_minimal = Provenance::new(SourceRef::new(SourceKind::Ai), Confidence::ONE);
    let std_custom = Provenance::new(
        SourceRef::new(SourceKind::custom("telemetry").unwrap())
            .with_uri("origin:tel")
            .unwrap(),
        Confidence::ZERO,
    );
    let ext_reviewed = Provenance::new(
        SourceRef::new(SourceKind::Human)
            .with_uri("origin:review")
            .unwrap()
            .with_title("Review Record")
            .unwrap()
            .with_captured_at("2026-01-02T03:04:05Z")
            .unwrap()
            .with_source_local_id("rev:1")
            .unwrap(),
        Confidence::new(0.95).unwrap(),
    )
    .with_review_status(ReviewStatus::Accepted)
    .with_extraction_method("manual_audit")
    .unwrap()
    .with_extractor_id("ext:1")
    .unwrap()
    .with_reviewer_id("reviewer:a")
    .unwrap()
    .with_reviewed_at("2026-01-03T00:00:00Z")
    .unwrap()
    .with_notes("verified against baseline")
    .unwrap();
    let ext_status_only = Provenance::new(
        SourceRef::new(SourceKind::Log),
        Confidence::new(0.5).unwrap(),
    )
    .with_review_status(ReviewStatus::Candidate);

    let patch = SpacePatch::new(s.clone())
        .upsert_cell(Cell::new(id("c_none"), s.clone(), 0, "node"))
        .upsert_cell(
            Cell::new(id("c_std_doc"), s.clone(), 0, "node").with_provenance(std_doc.clone()),
        )
        .upsert_cell(
            Cell::new(id("c_std_ai"), s.clone(), 0, "node").with_provenance(std_ai_minimal),
        )
        .upsert_cell(
            Cell::new(id("c_std_custom"), s.clone(), 0, "node").with_provenance(std_custom),
        )
        .upsert_cell(
            Cell::new(id("c_ext_full"), s.clone(), 0, "node").with_provenance(ext_reviewed.clone()),
        )
        .upsert_cell(
            Cell::new(id("c_ext_status"), s.clone(), 0, "node").with_provenance(ext_status_only),
        )
        .upsert_incidence(
            Incidence::new(
                id("i_std"),
                s.clone(),
                id("c_std_doc"),
                id("c_std_ai"),
                "links",
                IncidenceOrientation::Directed,
            )
            .with_provenance(std_doc),
        )
        .upsert_incidence(
            Incidence::new(
                id("i_ext"),
                s.clone(),
                id("c_std_ai"),
                id("c_ext_full"),
                "links",
                IncidenceOrientation::Directed,
            )
            .with_provenance(ext_reviewed),
        );

    mem.apply_space_patch(patch.clone()).unwrap();
    sql.apply_space_patch(patch).unwrap();
    assert_eq!(
        mem.export_snapshot().unwrap(),
        sql.export_snapshot().unwrap()
    );

    // Standard provenance rows omit provenance_json (NULL) while populating source_kind.
    for cid in ["c_std_doc", "c_std_ai", "c_std_custom"] {
        let (kind, json): (Option<String>, Option<String>) = sql
            .connection()
            .query_row(
                "SELECT source_kind, provenance_json FROM hg_cells WHERE cell_id = ?1",
                [cid],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert!(kind.is_some(), "expected source_kind for {cid}");
        assert!(json.is_none(), "expected NULL provenance_json for {cid}");
    }
    let (inc_std_kind, inc_std_json): (Option<String>, Option<String>) = sql
        .connection()
        .query_row(
            "SELECT source_kind, provenance_json FROM hg_incidences WHERE inc_id = 'i_std'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(inc_std_kind.as_deref(), Some("document"));
    assert!(inc_std_json.is_none());

    // Extended provenance rows retain provenance_json (NOT NULL).
    for cid in ["c_ext_full", "c_ext_status"] {
        let json: Option<String> = sql
            .connection()
            .query_row(
                "SELECT provenance_json FROM hg_cells WHERE cell_id = ?1",
                [cid],
                |r| r.get(0),
            )
            .unwrap();
        assert!(
            json.is_some(),
            "expected non-NULL provenance_json for {cid}"
        );
    }
    let inc_ext_json: Option<String> = sql
        .connection()
        .query_row(
            "SELECT provenance_json FROM hg_incidences WHERE inc_id = 'i_ext'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(inc_ext_json.is_some());
}

#[test]
fn has_undirected_flag_transitions_and_fast_path_parity() {
    let mut mem = InMemorySpaceStore::new();
    let mut sql = SqliteSpaceStore::open_in_memory().expect("open");
    let s = id("space:dir");
    mem.create_space(Space::new(s.clone(), "Dir")).unwrap();
    sql.create_space(Space::new(s.clone(), "Dir")).unwrap();

    let read_flag = |store: &SqliteSpaceStore| -> i64 {
        store
            .connection()
            .query_row(
                "SELECT has_undirected FROM hg_spaces WHERE space_id = 'space:dir'",
                [],
                |r| r.get(0),
            )
            .unwrap()
    };
    assert_eq!(read_flag(&sql), 0);

    // Directed-only space keeps has_undirected == 0.
    let init = SpacePatch::new(s.clone())
        .upsert_cell(Cell::new(id("a"), s.clone(), 0, "node"))
        .upsert_cell(Cell::new(id("b"), s.clone(), 0, "node"))
        .upsert_cell(Cell::new(id("c"), s.clone(), 0, "node"))
        .upsert_incidence(Incidence::new(
            id("e_ab"),
            s.clone(),
            id("a"),
            id("b"),
            "step",
            IncidenceOrientation::Directed,
        ))
        .upsert_incidence(Incidence::new(
            id("e_aa"),
            s.clone(),
            id("a"),
            id("a"),
            "self",
            IncidenceOrientation::Directed,
        ));
    mem.apply_space_patch(init.clone()).unwrap();
    sql.apply_space_patch(init).unwrap();
    assert_eq!(read_flag(&sql), 0);

    let query_ids = [id("a"), id("b"), id("c"), id("a"), id("missing")];
    for dir in [
        TraversalDirection::Outgoing,
        TraversalDirection::Incoming,
        TraversalDirection::Both,
    ] {
        assert_eq!(
            mem.incident_edges_batch(&s, &query_ids, dir, &[]).unwrap(),
            sql.incident_edges_batch(&s, &query_ids, dir, &[]).unwrap()
        );
        assert_eq!(
            mem.incident_edges_batch(&s, &[], dir, &[]).unwrap(),
            sql.incident_edges_batch(&s, &[], dir, &[]).unwrap()
        );
    }

    // Adding an undirected edge flips has_undirected -> 1.
    let add_u1 = SpacePatch::new(s.clone()).upsert_incidence(Incidence::new(
        id("u_bc"),
        s.clone(),
        id("b"),
        id("c"),
        "peer",
        IncidenceOrientation::Undirected,
    ));
    mem.apply_space_patch(add_u1.clone()).unwrap();
    sql.apply_space_patch(add_u1).unwrap();
    assert_eq!(read_flag(&sql), 1);
    for dir in [
        TraversalDirection::Outgoing,
        TraversalDirection::Incoming,
        TraversalDirection::Both,
    ] {
        assert_eq!(
            mem.incident_edges(&s, &id("c"), dir, &[]).unwrap(),
            sql.incident_edges(&s, &id("c"), dir, &[]).unwrap()
        );
        assert_eq!(
            mem.incident_edges_batch(&s, &query_ids, dir, &[]).unwrap(),
            sql.incident_edges_batch(&s, &query_ids, dir, &[]).unwrap()
        );
    }

    // Updating the sole undirected incidence to Directed flips has_undirected -> 0.
    let flip_to_dir = SpacePatch::new(s.clone()).upsert_incidence(Incidence::new(
        id("u_bc"),
        s.clone(),
        id("b"),
        id("c"),
        "peer",
        IncidenceOrientation::Directed,
    ));
    mem.apply_space_patch(flip_to_dir.clone()).unwrap();
    sql.apply_space_patch(flip_to_dir).unwrap();
    assert_eq!(read_flag(&sql), 0);

    // Two undirected edges: removing one keeps flag = 1, removing second sets flag = 0.
    let add_two = SpacePatch::new(s.clone())
        .upsert_incidence(Incidence::new(
            id("u1"),
            s.clone(),
            id("a"),
            id("c"),
            "peer",
            IncidenceOrientation::Undirected,
        ))
        .upsert_incidence(Incidence::new(
            id("u2"),
            s.clone(),
            id("b"),
            id("c"),
            "peer",
            IncidenceOrientation::Undirected,
        ));
    sql.apply_space_patch(add_two).unwrap();
    assert_eq!(read_flag(&sql), 1);
    sql.apply_space_patch(SpacePatch::new(s.clone()).remove_incidence(id("u1")))
        .unwrap();
    assert_eq!(read_flag(&sql), 1);
    sql.apply_space_patch(SpacePatch::new(s.clone()).remove_incidence(id("u2")))
        .unwrap();
    assert_eq!(read_flag(&sql), 0);

    // Cascade removal of endpoint cell clears has_undirected -> 0.
    sql.apply_space_patch(SpacePatch::new(s.clone()).upsert_incidence(Incidence::new(
        id("u3"),
        s.clone(),
        id("b"),
        id("c"),
        "peer",
        IncidenceOrientation::Undirected,
    )))
    .unwrap();
    assert_eq!(read_flag(&sql), 1);
    sql.apply_space_patch(
        SpacePatch::new(s.clone())
            .with_dangling_policy(DanglingPolicy::Cascade)
            .remove_cell(id("c")),
    )
    .unwrap();
    assert_eq!(read_flag(&sql), 0);

    // Failing patch rolls back has_undirected cleanly.
    let bad = SpacePatch::new(s.clone())
        .with_dangling_policy(DanglingPolicy::Reject)
        .upsert_incidence(Incidence::new(
            id("u_bad"),
            s.clone(),
            id("a"),
            id("b"),
            "peer",
            IncidenceOrientation::Undirected,
        ))
        .remove_cell(id("a"));
    assert!(sql.apply_space_patch(bad).is_err());
    assert_eq!(read_flag(&sql), 0);

    // clear_space resets has_undirected -> 0.
    sql.apply_space_patch(SpacePatch::new(s.clone()).upsert_incidence(Incidence::new(
        id("u_clear"),
        s.clone(),
        id("a"),
        id("b"),
        "peer",
        IncidenceOrientation::Undirected,
    )))
    .unwrap();
    assert_eq!(read_flag(&sql), 1);
    sql.with_transaction(|tx| tx.clear_space(&s)).unwrap();
    assert_eq!(read_flag(&sql), 0);
}

#[test]
fn batch_chunking_and_frontier_traversal_benchmark_sanity() {
    let mut mem = InMemorySpaceStore::new();
    let mut sql = SqliteSpaceStore::open_in_memory().expect("open");
    let s = id("space:wide");
    mem.create_space(Space::new(s.clone(), "Wide")).unwrap();
    sql.create_space(Space::new(s.clone(), "Wide")).unwrap();

    // 540 cells exercises multi-chunk IN (...) batching (> 500 chunk size) and wide BFS layers.
    let mut patch =
        SpacePatch::new(s.clone()).upsert_cell(Cell::new(id("n000"), s.clone(), 0, "node"));
    let mut all_ids = vec![id("n000")];
    for idx in 1..540usize {
        let cid = id(&format!("n{idx:03}"));
        all_ids.push(cid.clone());
        patch = patch.upsert_cell(Cell::new(cid.clone(), s.clone(), 0, "node"));
        let parent = id(&format!("n{:03}", (idx - 1) / 3));
        let rel = if idx % 2 == 0 { "even" } else { "odd" };
        patch = patch.upsert_incidence(Incidence::new(
            id(&format!("e{idx:03}")),
            s.clone(),
            parent,
            cid,
            rel,
            IncidenceOrientation::Directed,
        ));
    }
    mem.apply_space_patch(patch.clone()).unwrap();
    sql.apply_space_patch(patch).unwrap();

    for dir in [
        TraversalDirection::Outgoing,
        TraversalDirection::Incoming,
        TraversalDirection::Both,
    ] {
        assert_eq!(
            mem.incident_edges_batch(&s, &all_ids, dir, &[]).unwrap(),
            sql.incident_edges_batch(&s, &all_ids, dir, &[]).unwrap()
        );
        assert_eq!(
            mem.incident_edges_batch(&s, &all_ids, dir, &["even".to_owned()])
                .unwrap(),
            sql.incident_edges_batch(&s, &all_ids, dir, &["even".to_owned()])
                .unwrap()
        );
    }

    // Layer-by-layer reachability and bounded model checking match InMemorySpaceStore identically.
    let rq = ReachabilityQuery::new(s.clone(), id("n000"), id("n539"));
    assert_eq!(
        reachable_in(&mem, &rq).unwrap(),
        reachable_in(&sql, &rq).unwrap()
    );
    let rq_bounded = ReachabilityQuery::new(s.clone(), id("n000"), id("n539"))
        .with_options(TraversalOptions::new().with_max_depth(2));
    assert_eq!(
        reachable_in(&mem, &rq_bounded).unwrap(),
        reachable_in(&sql, &rq_bounded).unwrap()
    );

    let mc_bounded = ModelCheckingQuery::new(s.clone(), [id("n000")], [id("n539")])
        .with_options(ModelCheckingOptions::new().with_max_depth(2));
    assert_eq!(
        ModelChecker::new(&mem).check(&mc_bounded).unwrap(),
        ModelChecker::new(&sql).check(&mc_bounded).unwrap()
    );
    let ab_bounded = AlwaysBeforeQuery::new(s.clone(), [id("n000")], [id("n001")], [id("n010")])
        .with_options(ModelCheckingOptions::new().with_max_depth(2));
    assert_eq!(
        ModelChecker::new(&mem)
            .check_always_before(&ab_bounded)
            .unwrap(),
        ModelChecker::new(&sql)
            .check_always_before(&ab_bounded)
            .unwrap()
    );
    let de_bounded = DeadEndQuery::new(s.clone(), [id("n000")], [id("n539")])
        .with_options(ModelCheckingOptions::new().with_max_depth(2));
    assert_eq!(
        ModelChecker::new(&mem)
            .check_dead_ends(&de_bounded)
            .unwrap(),
        ModelChecker::new(&sql)
            .check_dead_ends(&de_bounded)
            .unwrap()
    );
}

#[test]
fn legacy_v1_schema_migration_backfills_columns_and_preserves_data() {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let base = std::env::temp_dir().join(format!("hg_sqlite_mig_{nanos}"));
    std::fs::create_dir_all(&base).unwrap();
    let db_path = base.join("legacy.db");

    // Create a v1 database without source_kind, has_undirected, or hg_accepted_resolutions.
    {
        let conn = rusqlite::Connection::open(&db_path).unwrap();
        conn.execute_batch(
            "CREATE TABLE hg_meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
             INSERT INTO hg_meta (key, value) VALUES ('hg_sqlite_schema_version', '1');
             CREATE TABLE hg_spaces (
                 space_id TEXT PRIMARY KEY,
                 name TEXT NOT NULL,
                 description TEXT,
                 space_only_contexts_json TEXT NOT NULL DEFAULT '[]'
             );
             CREATE TABLE hg_cells (
                 cell_id TEXT PRIMARY KEY,
                 space_id TEXT NOT NULL,
                 dimension INTEGER NOT NULL,
                 cell_type TEXT NOT NULL,
                 label TEXT,
                 source_uri TEXT,
                 source_local_id TEXT,
                 confidence REAL,
                 provenance_json TEXT,
                 boundary_json TEXT NOT NULL,
                 coboundary_json TEXT NOT NULL,
                 contexts_json TEXT NOT NULL
             );
             CREATE TABLE hg_cell_contexts (space_id TEXT NOT NULL, cell_id TEXT NOT NULL, context_id TEXT NOT NULL, PRIMARY KEY (cell_id, context_id));
             CREATE TABLE hg_cell_boundaries (space_id TEXT NOT NULL, cell_id TEXT NOT NULL, boundary_cell_id TEXT NOT NULL, PRIMARY KEY (cell_id, boundary_cell_id));
             CREATE TABLE hg_incidences (
                 inc_id TEXT PRIMARY KEY,
                 space_id TEXT NOT NULL,
                 from_cell_id TEXT NOT NULL,
                 to_cell_id TEXT NOT NULL,
                 relation_type TEXT NOT NULL,
                 orientation TEXT NOT NULL,
                 weight REAL,
                 source_uri TEXT,
                 source_local_id TEXT,
                 confidence REAL,
                 provenance_json TEXT
             );
             CREATE TABLE hg_complexes (complex_id TEXT PRIMARY KEY, space_id TEXT NOT NULL, name TEXT NOT NULL, complex_type_json TEXT NOT NULL, max_dimension INTEGER NOT NULL, cell_ids_json TEXT NOT NULL, incidence_ids_json TEXT NOT NULL);
             CREATE TABLE hg_complex_cells (space_id TEXT NOT NULL, complex_id TEXT NOT NULL, cell_id TEXT NOT NULL, PRIMARY KEY (complex_id, cell_id));
             CREATE TABLE hg_complex_incidences (space_id TEXT NOT NULL, complex_id TEXT NOT NULL, inc_id TEXT NOT NULL, PRIMARY KEY (complex_id, inc_id));",
        )
        .unwrap();
        let legacy_prov_json = serde_json::to_string(&prov("legacy:uri")).unwrap();
        conn.execute(
            "INSERT INTO hg_spaces (space_id, name) VALUES ('s_dir', 'Directed'), ('s_undir', 'Undirected')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO hg_cells (cell_id, space_id, dimension, cell_type, label, source_uri, confidence, provenance_json, boundary_json, coboundary_json, contexts_json)
             VALUES ('c1', 's_undir', 0, 'node', 'one', 'legacy:uri', 0.9, ?1, '[]', '[]', '[]'),
                    ('c2', 's_undir', 0, 'node', 'two', 'legacy:uri', 0.9, ?1, '[]', '[]', '[]')",
            [&legacy_prov_json],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO hg_incidences (inc_id, space_id, from_cell_id, to_cell_id, relation_type, orientation, source_uri, confidence, provenance_json)
             VALUES ('i_u', 's_undir', 'c1', 'c2', 'peer', 'undirected', 'legacy:uri', 0.9, ?1)",
            [&legacy_prov_json],
        )
        .unwrap();
    }

    let store = SqliteSpaceStore::open(&db_path).expect("migrate legacy db");
    assert_eq!(
        store
            .get_meta("hg_sqlite_schema_version")
            .unwrap()
            .as_deref(),
        Some(SQLITE_SCHEMA_VERSION)
    );
    let dir_flag: i64 = store
        .connection()
        .query_row(
            "SELECT has_undirected FROM hg_spaces WHERE space_id = 's_dir'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let undir_flag: i64 = store
        .connection()
        .query_row(
            "SELECT has_undirected FROM hg_spaces WHERE space_id = 's_undir'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(dir_flag, 0);
    assert_eq!(undir_flag, 1);

    let c1 = store.get_cell(&id("c1")).unwrap().unwrap();
    assert_eq!(c1.provenance, Some(prov("legacy:uri")));
    let outgoing_from_c2 = store
        .incident_edges(&id("s_undir"), &id("c2"), TraversalDirection::Outgoing, &[])
        .unwrap();
    assert_eq!(outgoing_from_c2.len(), 1);
    assert_eq!(outgoing_from_c2[0].id, id("i_u"));

    let _ = std::fs::remove_dir_all(base);
}

#[test]
fn accepted_resolutions_crud_filtering_and_tx_rollback() {
    let mut store = SqliteSpaceStore::open_in_memory().expect("open");
    let s1 = id("space:1");
    let s2 = id("space:2");
    store.create_space(Space::new(s1.clone(), "S1")).unwrap();
    store.create_space(Space::new(s2.clone(), "S2")).unwrap();

    // Missing space is rejected.
    let missing_space_res = AcceptedResolution::new(
        id("space:missing"),
        "k0",
        id("c1"),
        id("c2"),
        "resolves_to",
        Confidence::new(0.8).unwrap(),
        ReviewStatus::Accepted,
        "2026-01-01T00:00:00Z",
    );
    assert!(store
        .upsert_accepted_resolution(&missing_space_res)
        .is_err());

    let r1 = AcceptedResolution::new(
        s1.clone(),
        "key:b",
        id("c1"),
        id("t1"),
        "rel_a",
        Confidence::new(0.9).unwrap(),
        ReviewStatus::Accepted,
        "2026-01-01T00:00:00Z",
    )
    .with_notes("confirmed");
    let r2 = AcceptedResolution::new(
        s1.clone(),
        "key:a",
        id("c1"),
        id("t2"),
        "rel_b",
        Confidence::new(0.75).unwrap(),
        ReviewStatus::Reviewed,
        "2026-01-01T01:00:00Z",
    );
    let r3 = AcceptedResolution::new(
        s1.clone(),
        "key:c",
        id("c2"),
        id("t3"),
        "rel_a",
        Confidence::ONE,
        ReviewStatus::Accepted,
        "2026-01-01T02:00:00Z",
    );
    let r_other_space = AcceptedResolution::new(
        s2.clone(),
        "key:a",
        id("c1"),
        id("t9"),
        "rel_a",
        Confidence::new(0.6).unwrap(),
        ReviewStatus::Candidate,
        "2026-01-01T03:00:00Z",
    );

    store.upsert_accepted_resolution(&r1).unwrap();
    store.upsert_accepted_resolution(&r2).unwrap();
    store.upsert_accepted_resolution(&r3).unwrap();
    store.upsert_accepted_resolution(&r_other_space).unwrap();

    assert_eq!(
        store.get_accepted_resolution(&s1, "key:b").unwrap(),
        Some(r1.clone())
    );
    assert_eq!(
        store.get_accepted_resolution(&s1, "key:missing").unwrap(),
        None
    );

    // Deterministic ordering by resolution_key and filter combinations.
    assert_eq!(
        store.list_accepted_resolutions(&s1, None, None).unwrap(),
        vec![r2.clone(), r1.clone(), r3.clone()]
    );
    assert_eq!(
        store
            .list_accepted_resolutions(&s1, Some(&id("c1")), None)
            .unwrap(),
        vec![r2.clone(), r1.clone()]
    );
    assert_eq!(
        store
            .list_accepted_resolutions(&s1, None, Some("rel_a"))
            .unwrap(),
        vec![r1.clone(), r3.clone()]
    );
    assert_eq!(
        store
            .list_accepted_resolutions(&s1, Some(&id("c1")), Some("rel_a"))
            .unwrap(),
        vec![r1.clone()]
    );
    assert_eq!(
        store.list_accepted_resolutions(&s2, None, None).unwrap(),
        vec![r_other_space]
    );

    // Upsert updates existing entry in place.
    let mut r1_updated = r1.clone();
    r1_updated.target_cell_id = id("t1_v2");
    r1_updated.review_status = ReviewStatus::Rejected;
    r1_updated.notes = None;
    store.upsert_accepted_resolution(&r1_updated).unwrap();
    assert_eq!(
        store.get_accepted_resolution(&s1, "key:b").unwrap(),
        Some(r1_updated.clone())
    );

    // Transaction rollback reverts ledger writes atomically with graph writes.
    let rollback_res: higher_graphen_core::Result<()> = store.with_transaction(|tx| {
        tx.apply_space_patch(SpacePatch::new(s1.clone()).upsert_cell(Cell::new(
            id("temp_cell"),
            s1.clone(),
            0,
            "node",
        )))?;
        let r_tx = AcceptedResolution::new(
            s1.clone(),
            "key:rolled_back",
            id("temp_cell"),
            id("t1"),
            "rel_a",
            Confidence::ONE,
            ReviewStatus::Accepted,
            "2026-01-02T00:00:00Z",
        );
        tx.upsert_accepted_resolution(&r_tx)?;
        assert_eq!(
            tx.get_accepted_resolution(&s1, "key:rolled_back")?,
            Some(r_tx)
        );
        assert!(tx.remove_accepted_resolution(&s1, "key:b")?);
        Err(higher_graphen_core::CoreError::storage_failure(
            "test", "abort tx",
        ))
    });
    assert!(rollback_res.is_err());
    assert!(store.get_cell(&id("temp_cell")).unwrap().is_none());
    assert!(store
        .get_accepted_resolution(&s1, "key:rolled_back")
        .unwrap()
        .is_none());
    assert_eq!(
        store.get_accepted_resolution(&s1, "key:b").unwrap(),
        Some(r1_updated)
    );

    // clear_space retains persistent accepted resolutions; explicit remove deletes them.
    store.with_transaction(|tx| tx.clear_space(&s1)).unwrap();
    assert_eq!(
        store
            .list_accepted_resolutions(&s1, None, None)
            .unwrap()
            .len(),
        3
    );
    assert!(store.remove_accepted_resolution(&s1, "key:b").unwrap());
    assert!(!store.remove_accepted_resolution(&s1, "key:b").unwrap());
    assert_eq!(
        store
            .list_accepted_resolutions(&s1, None, None)
            .unwrap()
            .len(),
        2
    );
}
