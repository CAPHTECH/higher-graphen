//! Parity tests verifying `SqliteSpaceStore` matches `InMemorySpaceStore`
//! across patches, queries, traversals, analytics, model checking, and snapshots.

use higher_graphen_core::{Confidence, Id, Provenance, SourceKind, SourceRef};
use higher_graphen_reasoning::model_checking::{
    AlwaysBeforeQuery, DeadEndQuery, ModelChecker, ModelCheckingOptions, ModelCheckingQuery,
    RequiredEventQuery, SafetyStatus, TemporalCheckStatus,
};
use higher_graphen_store_sqlite::SqliteSpaceStore;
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
