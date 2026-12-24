use super::*;
use crate::space::{
    Cell, CellQuery, Complex, GraphAnalyticsInput, InMemorySpaceStore, Incidence,
    IncidenceOrientation, IncidenceQuery, Space, SpaceSnapshot,
};
use std::cell::Cell as StdCell;

fn id(value: &str) -> Id {
    Id::new(value).expect("valid id")
}

struct StrictLocalReader<'a> {
    inner: &'a InMemorySpaceStore,
    incident_calls: StdCell<usize>,
}

impl<'a> StrictLocalReader<'a> {
    fn new(inner: &'a InMemorySpaceStore) -> Self {
        Self {
            inner,
            incident_calls: StdCell::new(0),
        }
    }

    fn incident_calls(&self) -> usize {
        self.incident_calls.get()
    }
}

impl SpaceReader for StrictLocalReader<'_> {
    fn get_space(&self, id: &Id) -> Result<Option<Space>> {
        self.inner.get_space(id)
    }

    fn get_cell(&self, id: &Id) -> Result<Option<Cell>> {
        self.inner.get_cell(id)
    }

    fn get_incidence(&self, id: &Id) -> Result<Option<Incidence>> {
        self.inner.get_incidence(id)
    }

    fn get_complex(&self, id: &Id) -> Result<Option<Complex>> {
        self.inner.get_complex(id)
    }

    fn list_spaces(&self) -> Result<Vec<Space>> {
        panic!("subgraph analytics must not call list_spaces")
    }

    fn query_cells_view(&self, _query: &CellQuery) -> Result<Vec<Cell>> {
        panic!("subgraph analytics must not call query_cells_view")
    }

    fn query_incidences_view(&self, _query: &IncidenceQuery) -> Result<Vec<Incidence>> {
        panic!("subgraph analytics must not call query_incidences_view")
    }

    fn list_cells_in_space(&self, _space_id: &Id) -> Result<Vec<Cell>> {
        panic!("subgraph analytics must not call list_cells_in_space")
    }

    fn list_incidences_in_space(&self, _space_id: &Id) -> Result<Vec<Incidence>> {
        panic!("subgraph analytics must not call list_incidences_in_space")
    }

    fn list_complexes_in_space(&self, _space_id: &Id) -> Result<Vec<Complex>> {
        panic!("subgraph analytics must not call list_complexes_in_space")
    }

    fn incident_edges(
        &self,
        space_id: &Id,
        cell_id: &Id,
        direction: TraversalDirection,
        relation_types: &[String],
    ) -> Result<Vec<Incidence>> {
        self.incident_calls.set(self.incident_calls.get() + 1);
        self.inner
            .incident_edges(space_id, cell_id, direction, relation_types)
    }

    fn export_snapshot(&self) -> Result<SpaceSnapshot> {
        panic!("subgraph analytics must not call export_snapshot")
    }
}

fn chain_with_branch_store() -> InMemorySpaceStore {
    let mut store = InMemorySpaceStore::new();
    store
        .insert_space(Space::new(id("space-a"), "Local subgraph space"))
        .expect("insert space");
    for cell_id in ["a", "b", "c", "d", "e", "detached"] {
        store
            .insert_cell(Cell::new(id(cell_id), id("space-a"), 0, "node"))
            .expect("insert cell");
    }
    for (inc_id, from, to, rel) in [
        ("edge-ab", "a", "b", "depends_on"),
        ("edge-bc", "b", "c", "depends_on"),
        ("edge-bd", "b", "d", "depends_on"),
        ("edge-ce", "c", "e", "depends_on"),
        ("edge-de", "d", "e", "depends_on"),
        ("edge-alt", "a", "detached", "auxiliary"),
    ] {
        store
            .insert_incidence(Incidence::new(
                id(inc_id),
                id("space-a"),
                id(from),
                id(to),
                rel,
                IncidenceOrientation::Directed,
            ))
            .expect("insert incidence");
    }
    store
}

#[test]
fn unbounded_subgraph_matches_full_graph_analytics_without_full_space_load() {
    let store = chain_with_branch_store();
    let reader = StrictLocalReader::new(&store);

    let full_input = GraphAnalyticsInput::new(id("space-a"))
        .with_seed_cell_ids([id("a")])
        .with_relation_type("depends_on")
        .expect("relation")
        .in_direction(TraversalDirection::Outgoing);
    let full_report = store.analyze_graph(&full_input).expect("full analytics");

    let local_input = SubgraphAnalyticsInput::new(id("space-a"))
        .with_seed_cell_ids([id("a")])
        .with_relation_type("depends_on")
        .expect("relation")
        .in_direction(TraversalDirection::Outgoing);
    let local_report = analyze_subgraph_in(&reader, &local_input).expect("local analytics");

    assert_eq!(
        local_report.impact_cone_cell_ids,
        full_report.impact_cone_cell_ids
    );
    assert_eq!(
        local_report.dominator_candidates,
        full_report.dominator_candidates
    );
    assert!(!local_report.truncated);
    assert!(local_report.frontier_cell_ids.is_empty());
    assert!(local_report.boundary_cell_ids.is_empty());
    assert_eq!(local_report.summary_cell_ids, vec![id("b"), id("a")]);
    assert_eq!(reader.incident_calls(), 5);
}

#[test]
fn depth_bound_records_truncation_frontier_boundary_and_summary() {
    let store = chain_with_branch_store();
    let reader = StrictLocalReader::new(&store);
    let input = SubgraphAnalyticsInput::new(id("space-a"))
        .with_seed_cell_ids([id("a")])
        .with_relation_type("depends_on")
        .expect("relation")
        .in_direction(TraversalDirection::Outgoing)
        .with_max_depth(2);

    let report = analyze_subgraph_in(&reader, &input).expect("analyze subgraph");

    assert_eq!(
        report.impact_cone_cell_ids,
        vec![id("a"), id("b"), id("c"), id("d")]
    );
    assert!(report.truncated);
    assert_eq!(report.frontier_cell_ids, vec![id("c"), id("d")]);
    assert_eq!(report.boundary_cell_ids, vec![id("c"), id("d")]);
    assert_eq!(
        report.dominator_candidates,
        vec![GraphDominatorCandidate {
            dominator_cell_id: id("b"),
            dominated_cell_ids: vec![id("c"), id("d")],
        }]
    );
    assert_eq!(
        report.summary_cell_ids,
        vec![id("b"), id("c"), id("d"), id("a")]
    );
    assert_eq!(reader.incident_calls(), 4);

    let json = serde_json::to_string(&report).expect("serialize");
    let roundtrip: SubgraphAnalyticsReport = serde_json::from_str(&json).expect("deserialize");
    assert_eq!(roundtrip, report);
}

#[test]
fn max_cells_cap_truncates_deterministically_and_respects_summary_limit() {
    let store = chain_with_branch_store();
    let reader = StrictLocalReader::new(&store);
    let input = SubgraphAnalyticsInput::new(id("space-a"))
        .with_seed_cell_ids([id("a")])
        .with_relation_type("depends_on")
        .expect("relation")
        .in_direction(TraversalDirection::Outgoing)
        .with_max_cells(3)
        .with_summary_limit(2);

    let report = analyze_subgraph_in(&reader, &input).expect("analyze subgraph");

    assert_eq!(report.impact_cone_cell_ids, vec![id("a"), id("b"), id("c")]);
    assert!(report.truncated);
    assert_eq!(report.frontier_cell_ids, vec![id("b"), id("c")]);
    assert_eq!(report.boundary_cell_ids, vec![id("b"), id("c")]);
    assert_eq!(
        report.dominator_candidates,
        vec![GraphDominatorCandidate {
            dominator_cell_id: id("b"),
            dominated_cell_ids: vec![id("c")],
        }]
    );
    assert_eq!(report.summary_cell_ids, vec![id("b"), id("c")]);
    assert_eq!(reader.incident_calls(), 3);
}

#[test]
fn zero_max_cells_reports_truncation_without_expanding() {
    let store = chain_with_branch_store();
    let reader = StrictLocalReader::new(&store);
    let input = SubgraphAnalyticsInput::new(id("space-a"))
        .with_seed_cell_ids([id("a")])
        .with_max_cells(0);

    let report = analyze_subgraph_in(&reader, &input).expect("analyze subgraph");

    assert!(report.impact_cone_cell_ids.is_empty());
    assert!(report.truncated);
    assert!(report.dominator_candidates.is_empty());
    assert_eq!(reader.incident_calls(), 0);
}

#[test]
fn empty_seeds_returns_empty_report_without_touching_incidences() {
    let store = chain_with_branch_store();
    let reader = StrictLocalReader::new(&store);
    let input = SubgraphAnalyticsInput::new(id("space-a"));

    let report = analyze_subgraph_in(&reader, &input).expect("analyze subgraph");

    assert!(report.impact_cone_cell_ids.is_empty());
    assert!(!report.truncated);
    assert_eq!(reader.incident_calls(), 0);
}

#[test]
fn incoming_and_undirected_directions_expand_correctly() {
    let store = chain_with_branch_store();
    let input = SubgraphAnalyticsInput::new(id("space-a"))
        .with_seed_cell_ids([id("e")])
        .with_relation_type("depends_on")
        .expect("relation")
        .in_direction(TraversalDirection::Incoming)
        .with_max_depth(1);

    let report = store.analyze_subgraph(&input).expect("analyze subgraph");

    assert_eq!(report.impact_cone_cell_ids, vec![id("e"), id("c"), id("d")]);
    assert!(report.truncated);
    assert_eq!(report.frontier_cell_ids, vec![id("c"), id("d")]);
}

#[test]
fn deserialization_rejects_empty_relation_type_and_outside_seed_fails() {
    let bad_json = serde_json::json!({
        "space_id": "space-a",
        "seed_cell_ids": ["a"],
        "relation_types": ["   "],
        "direction": "outgoing"
    });
    assert!(serde_json::from_value::<SubgraphAnalyticsInput>(bad_json).is_err());

    let mut store = chain_with_branch_store();
    store
        .insert_space(Space::new(id("space-b"), "Other"))
        .expect("insert second space");
    store
        .insert_cell(Cell::new(id("other"), id("space-b"), 0, "node"))
        .expect("insert cell");
    let input = SubgraphAnalyticsInput::new(id("space-a")).with_seed_cell_ids([id("other")]);
    let error = store
        .analyze_subgraph(&input)
        .expect_err("outside seed must fail");
    assert_eq!(error.code(), "malformed_field");
}

#[test]
fn multi_seed_and_cyclic_subgraph_matches_full_graph_impact_cone() {
    let mut store = InMemorySpaceStore::new();
    store
        .insert_space(Space::new(id("space-c"), "Cyclic space"))
        .expect("insert space");
    for cell_id in ["n1", "n2", "n3", "n4", "n5"] {
        store
            .insert_cell(Cell::new(id(cell_id), id("space-c"), 0, "node"))
            .expect("insert cell");
    }
    for (inc_id, from, to) in [
        ("e12", "n1", "n2"),
        ("e23", "n2", "n3"),
        ("e31", "n3", "n1"),
        ("e45", "n4", "n5"),
    ] {
        store
            .insert_incidence(Incidence::new(
                id(inc_id),
                id("space-c"),
                id(from),
                id(to),
                "connects",
                IncidenceOrientation::Directed,
            ))
            .expect("insert incidence");
    }

    let reader = StrictLocalReader::new(&store);
    let full = store
        .analyze_graph(
            &GraphAnalyticsInput::new(id("space-c"))
                .with_seed_cell_ids([id("n1"), id("n4")])
                .in_direction(TraversalDirection::Outgoing),
        )
        .expect("full analytics");
    let local = analyze_subgraph_in(
        &reader,
        &SubgraphAnalyticsInput::new(id("space-c"))
            .with_seed_cell_ids([id("n1"), id("n4")])
            .in_direction(TraversalDirection::Outgoing),
    )
    .expect("local analytics");

    assert_eq!(local.impact_cone_cell_ids, full.impact_cone_cell_ids);
    assert_eq!(local.dominator_candidates, full.dominator_candidates);
    assert!(!local.truncated);
    assert_eq!(local.summary_cell_ids, vec![id("n1"), id("n4")]);
    assert_eq!(reader.incident_calls(), 5);
}

#[test]
fn zero_depth_and_missing_space_behave_deterministically() {
    let store = chain_with_branch_store();
    let reader = StrictLocalReader::new(&store);
    let zero_depth = SubgraphAnalyticsInput::new(id("space-a"))
        .with_seed_cell_ids([id("a")])
        .with_relation_type("depends_on")
        .expect("relation")
        .in_direction(TraversalDirection::Outgoing)
        .with_max_depth(0);
    let report = analyze_subgraph_in(&reader, &zero_depth).expect("zero depth");
    assert_eq!(report.impact_cone_cell_ids, vec![id("a")]);
    assert!(report.truncated);
    assert_eq!(report.frontier_cell_ids, vec![id("a")]);
    assert_eq!(report.boundary_cell_ids, vec![id("a")]);
    assert_eq!(report.summary_cell_ids, vec![id("a")]);
    assert_eq!(reader.incident_calls(), 1);

    let missing_space = SubgraphAnalyticsInput::new(id("space-missing"));
    let error = store
        .analyze_subgraph(&missing_space)
        .expect_err("missing space must fail");
    assert_eq!(error.code(), "malformed_field");
}

#[test]
fn excludes_cell_types_and_prioritizes_preferred_contexts_under_cap() {
    let mut store = InMemorySpaceStore::new();
    store
        .insert_space(Space::new(id("space-pref"), "Preferred contexts"))
        .expect("insert space");
    store
        .insert_cell(
            Cell::new(id("target"), id("space-pref"), 0, "fn").with_context(id("ctx:prod")),
        )
        .expect("target");
    store
        .insert_cell(Cell::new(id("skip-stub"), id("space-pref"), 0, "stub"))
        .expect("stub");
    for idx in 0..4 {
        store
            .insert_cell(
                Cell::new(id(&format!("a-test-{idx}")), id("space-pref"), 0, "fn")
                    .with_context(id("ctx:test")),
            )
            .expect("test caller");
        store
            .insert_incidence(Incidence::new(
                id(&format!("inc-t-{idx}")),
                id("space-pref"),
                id(&format!("a-test-{idx}")),
                id("target"),
                "calls",
                IncidenceOrientation::Directed,
            ))
            .expect("test inc");
    }
    store
        .insert_cell(
            Cell::new(id("z-prod"), id("space-pref"), 0, "fn").with_context(id("ctx:prod")),
        )
        .expect("prod caller");
    store
        .insert_incidence(Incidence::new(
            id("inc-prod"),
            id("space-pref"),
            id("z-prod"),
            id("target"),
            "calls",
            IncidenceOrientation::Directed,
        ))
        .expect("prod inc");
    store
        .insert_incidence(Incidence::new(
            id("inc-stub"),
            id("space-pref"),
            id("skip-stub"),
            id("target"),
            "calls",
            IncidenceOrientation::Directed,
        ))
        .expect("stub inc");

    let input = SubgraphAnalyticsInput::new(id("space-pref"))
        .with_seed_cell_ids([id("target")])
        .with_relation_type("calls")
        .expect("relation")
        .in_direction(TraversalDirection::Incoming)
        .with_excluded_cell_type("stub")
        .expect("excluded")
        .with_preferred_context_id(id("ctx:prod"))
        .with_max_cells(3);
    let report = store.analyze_subgraph(&input).expect("subgraph");

    assert!(!report.impact_cone_cell_ids.contains(&id("skip-stub")));
    assert!(report.impact_cone_cell_ids.contains(&id("z-prod")));
    assert_eq!(report.impact_cone_cell_ids[1], id("z-prod"));
}

#[test]
fn reports_articulation_bridges_and_bounded_two_seed_min_cut() {
    let store = chain_with_branch_store();
    let single = SubgraphAnalyticsInput::new(id("space-a"))
        .with_seed_cell_ids([id("a")])
        .with_relation_type("depends_on")
        .expect("relation")
        .in_direction(TraversalDirection::Outgoing);
    let single_report = store.analyze_subgraph(&single).expect("single report");
    assert!(single_report.articulation_cell_ids.contains(&id("b")));
    assert!(single_report.bridge_incidence_ids.contains(&id("edge-ab")));

    let pair = SubgraphAnalyticsInput::new(id("space-a"))
        .with_seed_cell_ids([id("a"), id("e")])
        .with_relation_type("depends_on")
        .expect("relation")
        .in_direction(TraversalDirection::Outgoing);
    let pair_report = store.analyze_subgraph(&pair).expect("pair report");
    assert_eq!(pair_report.min_cut_cell_sets, vec![vec![id("b")]]);

    // Directed 2-seed min-cut must also work when source ID > target ID lexicographically.
    let mut rev_store = InMemorySpaceStore::new();
    rev_store
        .insert_space(Space::new(id("space-rev"), "Reverse IDs"))
        .expect("space");
    for cid in ["z_src", "mid", "a_dst"] {
        rev_store
            .insert_cell(Cell::new(id(cid), id("space-rev"), 0, "node"))
            .expect("cell");
    }
    for (iid, from, to) in [("e1", "z_src", "mid"), ("e2", "mid", "a_dst")] {
        rev_store
            .insert_incidence(Incidence::new(
                id(iid),
                id("space-rev"),
                id(from),
                id(to),
                "calls",
                IncidenceOrientation::Directed,
            ))
            .expect("edge");
    }
    let rev_pair = SubgraphAnalyticsInput::new(id("space-rev"))
        .with_seed_cell_ids([id("z_src"), id("a_dst")])
        .with_relation_type("calls")
        .expect("rel")
        .in_direction(TraversalDirection::Outgoing);
    let rev_report = rev_store.analyze_subgraph(&rev_pair).expect("rev report");
    assert_eq!(rev_report.min_cut_cell_sets, vec![vec![id("mid")]]);
}

#[test]
fn between_seeds_only_ignores_irrelevant_fanout_and_finds_exact_min_cut() {
    let mut store = InMemorySpaceStore::new();
    store
        .insert_space(Space::new(id("space-st"), "ST Intersection"))
        .expect("space");
    for cid in ["z_src", "gate", "a_dst"] {
        store
            .insert_cell(Cell::new(id(cid), id("space-st"), 0, "node"))
            .expect("cell");
    }
    store
        .insert_incidence(Incidence::new(
            id("e_sg"),
            id("space-st"),
            id("z_src"),
            id("gate"),
            "calls",
            IncidenceOrientation::Directed,
        ))
        .expect("sg");
    store
        .insert_incidence(Incidence::new(
            id("e_gd"),
            id("space-st"),
            id("gate"),
            id("a_dst"),
            "calls",
            IncidenceOrientation::Directed,
        ))
        .expect("gd");
    // Add 60 dead-end callees off `z_src` that would exhaust `max_cells = 16` without s-t pruning.
    for i in 0..60 {
        let dead = format!("dead_{i:02}");
        store
            .insert_cell(Cell::new(id(&dead), id("space-st"), 0, "node"))
            .expect("dead cell");
        store
            .insert_incidence(Incidence::new(
                id(&format!("e_dead_{i:02}")),
                id("space-st"),
                id("z_src"),
                id(&dead),
                "calls",
                IncidenceOrientation::Directed,
            ))
            .expect("dead edge");
    }

    let query = SubgraphAnalyticsInput::new(id("space-st"))
        .with_seed_cell_ids([id("z_src"), id("a_dst")])
        .with_relation_type("calls")
        .expect("rel")
        .in_direction(TraversalDirection::Outgoing)
        .with_max_cells(16)
        .with_between_seeds_only(true);
    let report = store.analyze_subgraph(&query).expect("st report");
    assert!(!report.truncated, "expected exact s-t subgraph untruncated");
    assert_eq!(report.impact_cone_cell_ids.len(), 3);
    assert_eq!(report.min_cut_cell_sets, vec![vec![id("gate")]]);
}

#[test]
fn between_seeds_only_reports_articulation_points_for_ordered_seeds() {
    let mut fwd_store = InMemorySpaceStore::new();
    fwd_store
        .insert_space(Space::new(id("space-st-fwd"), "ST Fwd"))
        .expect("space");
    for cid in ["a_src", "m_gate", "z_dst"] {
        fwd_store
            .insert_cell(Cell::new(id(cid), id("space-st-fwd"), 0, "node"))
            .expect("cell");
    }
    for (iid, f, t) in [("e1", "a_src", "m_gate"), ("e2", "m_gate", "z_dst")] {
        fwd_store
            .insert_incidence(Incidence::new(
                id(iid),
                id("space-st-fwd"),
                id(f),
                id(t),
                "calls",
                IncidenceOrientation::Directed,
            ))
            .expect("edge");
    }
    let fwd_q = SubgraphAnalyticsInput::new(id("space-st-fwd"))
        .with_seed_cell_ids([id("a_src"), id("z_dst")])
        .with_relation_type("calls")
        .expect("rel")
        .in_direction(TraversalDirection::Outgoing)
        .with_max_cells(16)
        .with_between_seeds_only(true);
    let fwd_rep = fwd_store.analyze_subgraph(&fwd_q).expect("fwd report");
    assert!(fwd_rep.articulation_cell_ids.contains(&id("m_gate")));
    assert_eq!(fwd_rep.min_cut_cell_sets, vec![vec![id("m_gate")]]);
}
