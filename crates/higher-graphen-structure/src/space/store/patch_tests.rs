use super::super::*;
use super::InMemorySpaceStore;
use higher_graphen_core::{Confidence, Id, Provenance, SourceKind, SourceRef};

fn id(value: &str) -> Id {
    Id::new(value).expect("valid id")
}

fn prov(uri: &str) -> Provenance {
    Provenance::new(
        SourceRef::new(SourceKind::Code)
            .with_uri(uri)
            .expect("valid uri"),
        Confidence::new(0.95).expect("valid confidence"),
    )
}

fn seeded_store() -> InMemorySpaceStore {
    let mut store = InMemorySpaceStore::new();
    store
        .insert_space(Space::new(id("space:main"), "Main"))
        .expect("insert space");
    store
        .insert_cell(
            Cell::new(id("cell:a"), id("space:main"), 0, "node")
                .with_label("a")
                .with_context(id("ctx:core"))
                .with_provenance(prov("file://a.rs")),
        )
        .expect("insert cell a");
    store
        .insert_cell(
            Cell::new(id("cell:b"), id("space:main"), 0, "node")
                .with_label("b")
                .with_context(id("ctx:core"))
                .with_provenance(prov("file://b.rs")),
        )
        .expect("insert cell b");
    store
        .insert_cell(
            Cell::new(id("cell:hi"), id("space:main"), 1, "edge_cell")
                .with_boundary_cell(id("cell:a"))
                .with_provenance(prov("file://a.rs")),
        )
        .expect("insert cell hi");
    store
        .insert_incidence(
            Incidence::new(
                id("inc:ab"),
                id("space:main"),
                id("cell:a"),
                id("cell:b"),
                "calls",
                IncidenceOrientation::Directed,
            )
            .with_provenance(prov("file://a.rs")),
        )
        .expect("insert inc ab");
    store
        .insert_incidence(
            Incidence::new(
                id("inc:ba"),
                id("space:main"),
                id("cell:b"),
                id("cell:a"),
                "calls",
                IncidenceOrientation::Directed,
            )
            .with_provenance(prov("file://b.rs")),
        )
        .expect("insert inc ba");
    store
        .construct_complex(
            id("cx:main"),
            id("space:main"),
            "Main complex",
            ComplexType::CellComplex,
            [id("cell:a"), id("cell:b"), id("cell:hi")],
            [id("inc:ab"), id("inc:ba")],
        )
        .expect("construct complex");
    store
}

#[test]
fn apply_patch_rolls_back_atomically_on_invalid_op() {
    let mut store = seeded_store();
    let before = store.clone();

    let bad_patch = SpacePatch::new(id("space:main"))
        .upsert_cell(
            Cell::new(id("cell:c"), id("space:main"), 0, "node")
                .with_provenance(prov("file://c.rs")),
        )
        .remove_cell(id("cell:missing"));

    let err = store.apply_patch(bad_patch).expect_err("should fail");
    assert_eq!(err.code(), "malformed_field");
    assert_eq!(store, before);
}

#[test]
fn apply_patch_rejects_wrong_space_elements() {
    let mut store = seeded_store();
    store
        .insert_space(Space::new(id("space:other"), "Other"))
        .expect("insert other");
    let before = store.clone();

    let bad_patch = SpacePatch::new(id("space:main")).upsert_cell(Cell::new(
        id("cell:x"),
        id("space:other"),
        0,
        "node",
    ));
    assert!(store.apply_patch(bad_patch).is_err());
    assert_eq!(store, before);
}

#[test]
fn apply_patch_rejects_dangling_removal_under_reject_policy() {
    let mut store = seeded_store();
    let before = store.clone();

    let patch = SpacePatch::new(id("space:main")).remove_cell(id("cell:a"));
    let err = store
        .apply_patch(patch)
        .expect_err("should reject dangling");
    assert!(err.to_string().contains("inc:ab"));
    assert!(err.to_string().contains("cell:hi"));
    assert!(err.to_string().contains("cx:main"));
    assert_eq!(store, before);
}

#[test]
fn apply_patch_cascades_dependent_refs_and_updates_complex_max_dimension() {
    let mut store = seeded_store();
    let patch = SpacePatch::new(id("space:main"))
        .with_dangling_policy(DanglingPolicy::Cascade)
        .remove_cell(id("cell:a"));

    let receipt = store.apply_patch(patch).expect("cascade should succeed");
    assert_eq!(receipt.removed_cell_ids, vec![id("cell:a"), id("cell:hi")]);
    assert_eq!(
        receipt.removed_incidence_ids,
        vec![id("inc:ab"), id("inc:ba")]
    );
    assert!(store.cell(&id("cell:a")).is_none());
    assert!(store.cell(&id("cell:hi")).is_none());
    assert!(store.incidence(&id("inc:ab")).is_none());
    assert!(store.incidence(&id("inc:ba")).is_none());
    let cx = store.complex(&id("cx:main")).expect("complex");
    assert_eq!(cx.cell_ids, vec![id("cell:b")]);
    assert!(cx.incidence_ids.is_empty());
    assert_eq!(cx.max_dimension, 0);
}

#[test]
fn cascade_removes_transitive_higher_dimension_cofaces() {
    let mut store = seeded_store();
    store
        .insert_cell(
            Cell::new(id("cell:face"), id("space:main"), 2, "face")
                .with_boundary_cell(id("cell:hi")),
        )
        .expect("insert 2-cell");
    store
        .insert_incidence(Incidence::new(
            id("inc:face_b"),
            id("space:main"),
            id("cell:face"),
            id("cell:b"),
            "touches",
            IncidenceOrientation::Directed,
        ))
        .expect("insert face incidence");

    let patch = SpacePatch::new(id("space:main"))
        .with_dangling_policy(DanglingPolicy::Cascade)
        .remove_cell(id("cell:a"));
    let receipt = store.apply_patch(patch).expect("transitive cascade");
    assert_eq!(
        receipt.removed_cell_ids,
        vec![id("cell:a"), id("cell:face"), id("cell:hi")]
    );
    assert!(store.incidence(&id("inc:face_b")).is_none());
    assert!(store.cell(&id("cell:b")).is_some());
}

#[test]
fn apply_patch_preserves_space_level_context_ids() {
    let mut store = InMemorySpaceStore::new();
    let mut space = Space::new(id("space:ctx"), "Ctx");
    space.context_ids = vec![id("ctx:space-only")];
    store.insert_space(space).expect("insert space");

    let empty = SpacePatch::new(id("space:ctx"));
    store.apply_patch(empty).expect("empty patch");
    assert_eq!(
        store.space(&id("space:ctx")).expect("space").context_ids,
        vec![id("ctx:space-only")]
    );

    let add_cell = SpacePatch::new(id("space:ctx")).upsert_cell(
        Cell::new(id("cell:x"), id("space:ctx"), 0, "node").with_context(id("ctx:cell")),
    );
    store.apply_patch(add_cell).expect("add cell");
    assert_eq!(
        store.space(&id("space:ctx")).expect("space").context_ids,
        vec![id("ctx:cell"), id("ctx:space-only")]
    );

    let rm_cell = SpacePatch::new(id("space:ctx")).remove_cell(id("cell:x"));
    store.apply_patch(rm_cell).expect("remove cell");
    assert_eq!(
        store.space(&id("space:ctx")).expect("space").context_ids,
        vec![id("ctx:space-only")]
    );
}

#[test]
fn apply_patch_allows_remove_and_reinsert_of_same_cell() {
    let mut store = InMemorySpaceStore::new();
    store
        .insert_space(Space::new(id("space:re"), "Re"))
        .expect("space");
    store
        .insert_cell(Cell::new(id("cell:k"), id("space:re"), 0, "node").with_label("v1"))
        .expect("cell");

    let patch = SpacePatch::new(id("space:re"))
        .remove_cell(id("cell:k"))
        .upsert_cell(Cell::new(id("cell:k"), id("space:re"), 0, "node").with_label("v2"));
    let receipt = store.apply_patch(patch).expect("remove then reinsert");
    assert_eq!(receipt.updated_cell_ids, vec![id("cell:k")]);
    assert!(receipt.added_cell_ids.is_empty());
    assert!(receipt.removed_cell_ids.is_empty());
    assert_eq!(
        store.cell(&id("cell:k")).expect("k").label.as_deref(),
        Some("v2")
    );
}

#[test]
fn upsert_cell_preserves_incoming_coboundary_and_updates_boundary_links() {
    let mut store = seeded_store();
    let patch = SpacePatch::new(id("space:main"))
        .upsert_cell(
            Cell::new(id("cell:a"), id("space:main"), 0, "node")
                .with_label("a-updated")
                .with_context(id("ctx:new"))
                .with_provenance(prov("file://a.rs")),
        )
        .upsert_cell(
            Cell::new(id("cell:hi"), id("space:main"), 1, "edge_cell")
                .with_boundary_cell(id("cell:b"))
                .with_provenance(prov("file://a.rs")),
        );

    let receipt = store.apply_patch(patch).expect("upsert should succeed");
    assert_eq!(
        receipt.updated_cell_ids,
        vec![id("cell:a"), id("cell:b"), id("cell:hi")]
    );
    assert_eq!(
        receipt.changed_cell_ids(),
        vec![id("cell:a"), id("cell:b"), id("cell:hi")]
    );
    assert_eq!(
        store.cell(&id("cell:a")).expect("a").label.as_deref(),
        Some("a-updated")
    );
    assert!(store.cell(&id("cell:a")).expect("a").coboundary.is_empty());
    assert_eq!(
        store.cell(&id("cell:b")).expect("b").coboundary,
        vec![id("cell:hi")]
    );
    let space = store.space(&id("space:main")).expect("space");
    assert!(space.context_ids.contains(&id("ctx:new")));
}

#[test]
fn replace_by_source_uri_is_idempotent() {
    let mut store = InMemorySpaceStore::new();
    store
        .insert_space(Space::new(id("space:code"), "Code"))
        .expect("space");
    let a_cells = vec![
        Cell::new(id("sym:a"), id("space:code"), 0, "fn").with_provenance(prov("file://a.rs"))
    ];

    let patch_a = store
        .build_replace_by_source_uri_patch(
            id("space:code"),
            "file://a.rs",
            a_cells.clone(),
            vec![],
            DanglingPolicy::Reject,
        )
        .expect("patch a");
    store.apply_patch(patch_a).expect("apply a");

    let repeat_a = store
        .build_replace_by_source_uri_patch(
            id("space:code"),
            "file://a.rs",
            a_cells,
            vec![],
            DanglingPolicy::Reject,
        )
        .expect("repeat a");
    assert!(store.apply_patch(repeat_a).expect("repeat apply").is_noop());
}

#[test]
fn replace_by_source_uri_commutes_for_disjoint_origins() {
    let a_cells = vec![
        Cell::new(id("sym:a"), id("space:code"), 0, "fn").with_provenance(prov("file://a.rs"))
    ];
    let b_cells = vec![
        Cell::new(id("sym:b"), id("space:code"), 0, "fn").with_provenance(prov("file://b.rs"))
    ];

    let mut store_ab = InMemorySpaceStore::new();
    store_ab
        .insert_space(Space::new(id("space:code"), "Code"))
        .expect("space");
    let mut store_ba = store_ab.clone();

    apply_origin(&mut store_ab, "file://a.rs", a_cells.clone());
    apply_origin(&mut store_ab, "file://b.rs", b_cells.clone());
    apply_origin(&mut store_ba, "file://b.rs", b_cells);
    apply_origin(&mut store_ba, "file://a.rs", a_cells);
    assert_eq!(store_ab, store_ba);
}

fn apply_origin(store: &mut InMemorySpaceStore, uri: &str, cells: Vec<Cell>) {
    let patch = store
        .build_replace_by_source_uri_patch(
            id("space:code"),
            uri,
            cells,
            vec![],
            DanglingPolicy::Reject,
        )
        .expect("build origin patch");
    store.apply_patch(patch).expect("apply origin patch");
}

#[test]
fn query_source_uri_and_incidence_selectors_filter_accurately() {
    let store = seeded_store();
    let a_cells = store.query_cells(
        &CellQuery::new()
            .in_space(id("space:main"))
            .with_source_uri("file://a.rs"),
    );
    assert_eq!(a_cells.len(), 2);

    let calls_from_a = store.query_incidences(
        &IncidenceQuery::new()
            .in_space(id("space:main"))
            .from_cell(id("cell:a"))
            .of_relation_type("calls")
            .with_source_uri("file://a.rs"),
    );
    assert_eq!(calls_from_a.len(), 1);
    assert_eq!(calls_from_a[0].id, id("inc:ab"));
}

#[test]
fn snapshot_round_trips_and_rejects_tampered_references() {
    let store = seeded_store();
    let json = serde_json::to_string(&store.snapshot()).expect("serialize snapshot");
    let snapshot: SpaceSnapshot = serde_json::from_str(&json).expect("deserialize snapshot");
    let restored = InMemorySpaceStore::from_snapshot(snapshot.clone()).expect("restore snapshot");
    assert_eq!(restored, store);

    let mut tampered = snapshot;
    tampered.incidences[0].to_cell_id = id("cell:ghost");
    assert!(InMemorySpaceStore::from_snapshot(tampered).is_err());
}
