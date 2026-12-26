use super::*;
use crate::space::{analyze_graph_in, GraphAnalyticsInput, IncidenceOrientation, Space};

fn id(raw: &str) -> Id {
    Id::new(raw).expect("valid id")
}

fn mk_cell(sp: &Id, cid: &str, ctype: &str) -> Cell {
    Cell {
        id: id(cid),
        space_id: sp.clone(),
        dimension: 0,
        cell_type: ctype.to_owned(),
        label: Some(cid.to_owned()),
        provenance: None,
        boundary: Vec::new(),
        coboundary: Vec::new(),
        context_ids: Vec::new(),
    }
}

fn mk_inc(sp: &Id, iid: &str, from: &str, to: &str, rel: &str) -> Incidence {
    Incidence {
        id: id(iid),
        space_id: sp.clone(),
        from_cell_id: id(from),
        to_cell_id: id(to),
        relation_type: rel.to_owned(),
        orientation: IncidenceOrientation::Directed,
        weight: None,
        provenance: None,
    }
}

fn sample_store() -> (InMemorySpaceStore, Id) {
    let mut store = InMemorySpaceStore::new();
    let sp = id("space:demo");
    store
        .insert_space(Space::new(sp.clone(), "Demo"))
        .expect("space");
    for (cid, ty) in [
        ("a", "code.fn"),
        ("b", "code.fn"),
        ("c", "code.fn"),
        ("d", "code.fn"),
        ("skip", "meta.note"),
    ] {
        store.insert_cell(mk_cell(&sp, cid, ty)).expect("cell");
    }
    for (iid, f, t, r) in [
        ("e1", "a", "b", "calls"),
        ("e2", "b", "c", "calls"),
        ("e3", "c", "d", "calls"),
        ("e4", "a", "skip", "calls"),
    ] {
        store
            .insert_incidence(mk_inc(&sp, iid, f, t, r))
            .expect("inc");
    }
    (store, sp)
}

#[test]
fn extracts_bounded_depth_and_reports_boundary_and_truncation() {
    let (store, sp) = sample_store();
    let input = SubgraphExtractInput::new(sp.clone())
        .with_seed_cell_ids([id("a")])
        .in_direction(TraversalDirection::Outgoing)
        .with_max_depth(1)
        .with_max_cells(10)
        .with_excluded_cell_types(["meta.note"])
        .expect("excl");
    let ext = extract_k_hop_store_in(&store, &input).expect("extract");
    assert!(ext.truncated);
    assert_eq!(ext.admitted_cell_ids, vec![id("a"), id("b")]);
    assert_eq!(ext.boundary_cell_ids, vec![id("b")]);
    assert_eq!(ext.store.count_cells_in_space(&sp).expect("count"), 2);

    // Extracted store feeds directly into existing SpaceReader analytics.
    let report = analyze_graph_in(
        &ext.store,
        &GraphAnalyticsInput::new(sp).with_seed_cell_ids([id("a")]),
    )
    .expect("analytics");
    assert_eq!(report.impact_cone_cell_ids, vec![id("a"), id("b")]);
}

#[test]
fn max_cells_truncates_and_marks_boundary() {
    let (store, sp) = sample_store();
    let input = SubgraphExtractInput::new(sp)
        .with_seed_cell_ids([id("a")])
        .in_direction(TraversalDirection::Outgoing)
        .with_max_depth(5)
        .with_max_cells(2)
        .with_excluded_cell_types(["meta.note"])
        .expect("excl");
    let ext = extract_k_hop_store_in(&store, &input).expect("extract");
    assert!(ext.truncated);
    assert_eq!(ext.admitted_cell_ids, vec![id("a"), id("b")]);
    assert_eq!(ext.boundary_cell_ids, vec![id("b")]);
}

#[test]
fn rejects_zero_max_cells_or_empty_seeds() {
    let (store, sp) = sample_store();
    assert!(extract_k_hop_store_in(
        &store,
        &SubgraphExtractInput::new(sp.clone()).with_max_cells(0)
    )
    .is_err());
    assert!(extract_k_hop_store_in(
        &store,
        &SubgraphExtractInput::new(sp)
            .with_seed_cell_ids([id("a")])
            .with_max_cells(0)
    )
    .is_err());
}
