use super::*;
use higher_graphen_core::Severity;
use higher_graphen_structure::space::{
    Cell, CellQuery, Complex, ComplexType, InMemorySpaceStore, Incidence, IncidenceOrientation,
    IncidenceQuery, Space, SpaceSnapshot,
};
use std::cell::Cell as StdCell;

fn id(value: &str) -> Id {
    Id::new(value).expect("valid id")
}

struct LocalOnlyReader<'a> {
    inner: &'a InMemorySpaceStore,
    incident_calls: StdCell<usize>,
}

impl<'a> LocalOnlyReader<'a> {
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

impl SpaceReader for LocalOnlyReader<'_> {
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
        panic!("scoped projection must not call list_spaces")
    }

    fn query_cells_view(&self, _query: &CellQuery) -> Result<Vec<Cell>> {
        panic!("scoped projection must not call query_cells_view")
    }

    fn query_incidences_view(&self, _query: &IncidenceQuery) -> Result<Vec<Incidence>> {
        panic!("scoped projection must not call query_incidences_view")
    }

    fn list_cells_in_space(&self, _space_id: &Id) -> Result<Vec<Cell>> {
        panic!("scoped projection must not call list_cells_in_space")
    }

    fn list_incidences_in_space(&self, _space_id: &Id) -> Result<Vec<Incidence>> {
        panic!("scoped projection must not call list_incidences_in_space")
    }

    fn list_complexes_in_space(&self, _space_id: &Id) -> Result<Vec<Complex>> {
        panic!("scoped projection must not call list_complexes_in_space")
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
        panic!("scoped projection must not call export_snapshot")
    }
}

fn hierarchical_store() -> InMemorySpaceStore {
    let mut store = InMemorySpaceStore::new();
    store
        .insert_space(Space::new(id("space-h"), "Hierarchical space"))
        .expect("insert space");
    for (cell_id, dim, cell_type, label) in [
        ("v0", 0, "atom", "Atom zero"),
        ("v1", 0, "atom", "Atom one"),
        ("v2", 0, "atom", "Atom two"),
        ("v3", 0, "atom", "Atom external"),
    ] {
        store
            .insert_cell(Cell::new(id(cell_id), id("space-h"), dim, cell_type).with_label(label))
            .expect("insert 0-cell");
    }
    store
        .insert_cell(
            Cell::new(id("e01"), id("space-h"), 1, "segment")
                .with_label("Segment 01")
                .with_boundary_cell(id("v0"))
                .with_boundary_cell(id("v1")),
        )
        .expect("insert 1-cell");
    store
        .insert_cell(
            Cell::new(id("face0"), id("space-h"), 2, "region")
                .with_label("Region zero")
                .with_boundary_cell(id("e01")),
        )
        .expect("insert 2-cell");
    for (inc_id, from, to) in [
        ("i-01", "v0", "v1"),
        ("i-12", "v1", "v2"),
        ("i-23", "v2", "v3"),
    ] {
        store
            .insert_incidence(Incidence::new(
                id(inc_id),
                id("space-h"),
                id(from),
                id(to),
                "links",
                IncidenceOrientation::Undirected,
            ))
            .expect("insert incidence");
    }
    store
        .construct_complex(
            id("cx-core"),
            id("space-h"),
            "Core complex",
            ComplexType::CellComplex,
            ["v0", "v1", "v2", "e01", "face0"].into_iter().map(id),
            ["i-01", "i-12"].into_iter().map(id),
        )
        .expect("construct complex");
    store
}

#[test]
fn complex_scoped_projection_prioritizes_dimension_and_boundary_with_loss_metrics() {
    let store = hierarchical_store();
    let reader = LocalOnlyReader::new(&store);
    let input = BudgetedProjectionInput::new(id("space-h"), 3)
        .with_projection_id(id("proj:core-budgeted"))
        .in_complex(id("cx-core"));

    let report = project_budgeted_in(&reader, &input).expect("budgeted projection");

    assert_eq!(report.eligible_cell_count, 5);
    assert_eq!(
        report.included_cell_ids,
        vec![id("face0"), id("e01"), id("v2")]
    );
    assert_eq!(report.omitted_cell_ids, vec![id("v0"), id("v1")]);
    assert_eq!(report.omitted_count, 2);
    assert!(report.truncated);
    assert!((report.coverage_ratio - 0.6).abs() < 1e-12);
    assert_eq!(report.entries[0].dimension, 2);
    assert_eq!(report.entries[1].dimension, 1);
    assert!(report.entries[2].is_boundary);
    assert_eq!(report.entries[2].priority_rank, 2);
    assert_eq!(
        report.loss_report.metric.projection_id,
        id("proj:core-budgeted")
    );
    assert_eq!(report.loss_report.metric.source_cardinality, 5);
    assert_eq!(report.loss_report.metric.projected_cardinality, 3);
    assert_eq!(
        report.loss_report.metric.omitted_source_ids,
        report.omitted_cell_ids
    );
    assert_eq!(
        report.loss_report.metric.declared_loss_source_ids,
        report.omitted_cell_ids
    );
    assert!(report.loss_report.ambiguity.obstructions.is_empty());
    assert_eq!(report.loss_report.ambiguity.risk_severity, Severity::Low);
    assert_eq!(reader.incident_calls(), 5);

    let json = serde_json::to_string(&report).expect("serialize");
    let roundtrip: BudgetedProjectionReport = serde_json::from_str(&json).expect("deserialize");
    assert_eq!(roundtrip, report);
}

#[test]
fn seeded_depth_projection_prioritizes_seeds_then_boundary_and_connectivity() {
    let store = hierarchical_store();
    let reader = LocalOnlyReader::new(&store);
    let input = BudgetedProjectionInput::new(id("space-h"), 2)
        .with_seed_cell_ids([id("v0")])
        .with_relation_type("links")
        .expect("relation")
        .with_max_depth(2);

    let report = project_budgeted_in(&reader, &input).expect("seeded projection");

    assert_eq!(report.eligible_cell_count, 3);
    assert_eq!(report.included_cell_ids, vec![id("v0"), id("v1")]);
    assert_eq!(report.omitted_cell_ids, vec![id("v2")]);
    assert!(report.entries[0].is_seed);
    assert_eq!(report.entries[0].depth, Some(0));
    assert!(report.entries[1].is_boundary);
    assert_eq!(report.entries[1].connectivity, 3);
    assert_eq!(report.entries[1].depth, Some(1));
    assert_eq!(report.loss_report.metric.source_cardinality, 3);
    assert_eq!(report.loss_report.metric.projected_cardinality, 2);
    assert_eq!(report.loss_report.metric.omitted_source_ids, vec![id("v2")]);
    assert_eq!(reader.incident_calls(), 3);
}

#[test]
fn boundary_cell_beats_interior_cell_at_same_dimension() {
    let mut store = InMemorySpaceStore::new();
    store
        .insert_space(Space::new(id("space-b"), "Boundary priority"))
        .expect("insert space");
    for cell_id in ["s", "interior", "frontier", "beyond"] {
        store
            .insert_cell(Cell::new(id(cell_id), id("space-b"), 0, "node"))
            .expect("insert cell");
    }
    for (inc_id, from, to) in [
        ("e1", "s", "interior"),
        ("e2", "interior", "frontier"),
        ("e3", "frontier", "beyond"),
    ] {
        store
            .insert_incidence(Incidence::new(
                id(inc_id),
                id("space-b"),
                id(from),
                id(to),
                "flows_to",
                IncidenceOrientation::Directed,
            ))
            .expect("insert incidence");
    }

    let reader = LocalOnlyReader::new(&store);
    let input = BudgetedProjectionInput::new(id("space-b"), 2)
        .with_seed_cell_ids([id("s")])
        .in_direction(TraversalDirection::Outgoing)
        .with_max_depth(2);
    let report = project_budgeted_in(&reader, &input).expect("budgeted projection");

    assert_eq!(report.eligible_cell_count, 3);
    assert_eq!(report.included_cell_ids, vec![id("s"), id("frontier")]);
    assert_eq!(report.omitted_cell_ids, vec![id("interior")]);
    assert!(report.entries[1].is_boundary);
    assert_eq!(report.entries[1].depth, Some(2));
}

#[test]
fn complex_and_seed_combined_scope_respects_both_boundaries() {
    let store = hierarchical_store();
    let reader = LocalOnlyReader::new(&store);
    let input = BudgetedProjectionInput::new(id("space-h"), 2)
        .in_complex(id("cx-core"))
        .with_seed_cell_ids([id("v1")])
        .with_relation_type("links")
        .expect("relation")
        .with_max_depth(3);

    let report = project_budgeted_in(&reader, &input).expect("combined scope");

    assert_eq!(report.eligible_cell_count, 3);
    assert_eq!(report.included_cell_ids, vec![id("v1"), id("v0")]);
    assert_eq!(report.omitted_cell_ids, vec![id("v2")]);
    assert_eq!(reader.incident_calls(), 3);
}

#[test]
fn zero_budget_and_full_budget_report_exact_loss_accounting() {
    let store = hierarchical_store();

    let zero_input = BudgetedProjectionInput::new(id("space-h"), 0).in_complex(id("cx-core"));
    let zero_report = project_budgeted_in(&store, &zero_input).expect("zero budget");
    assert!(zero_report.included_cell_ids.is_empty());
    assert_eq!(zero_report.omitted_count, 5);
    assert!(zero_report.truncated);
    assert_eq!(zero_report.coverage_ratio, 0.0);
    assert_eq!(zero_report.loss_report.metric.source_cardinality, 5);
    assert_eq!(zero_report.loss_report.metric.projected_cardinality, 0);
    assert_eq!(zero_report.loss_report.metric.omitted_source_ids.len(), 5);

    let full_input = BudgetedProjectionInput::new(id("space-h"), 10);
    let full_report = project_budgeted_in(&store, &full_input).expect("full budget");
    assert_eq!(full_report.eligible_cell_count, 6);
    assert_eq!(full_report.included_cell_ids.len(), 6);
    assert!(full_report.omitted_cell_ids.is_empty());
    assert_eq!(full_report.omitted_count, 0);
    assert!(!full_report.truncated);
    assert_eq!(full_report.coverage_ratio, 1.0);
    assert!(full_report.loss_report.metric.omitted_source_ids.is_empty());
    assert!(full_report.loss_report.ambiguity.obstructions.is_empty());
}

#[test]
fn empty_space_projection_has_full_coverage_and_zero_omissions() {
    let mut store = InMemorySpaceStore::new();
    store
        .insert_space(Space::new(id("space-empty"), "Empty"))
        .expect("insert space");
    let input = BudgetedProjectionInput::new(id("space-empty"), 4);

    let report = project_budgeted_in(&store, &input).expect("empty projection");

    assert_eq!(report.eligible_cell_count, 0);
    assert_eq!(report.omitted_count, 0);
    assert!(!report.truncated);
    assert_eq!(report.coverage_ratio, 1.0);
    assert_eq!(report.loss_report.metric.source_cardinality, 0);
    assert_eq!(report.loss_report.metric.projected_cardinality, 0);
}

#[test]
fn rejects_missing_complex_outside_seed_and_blank_relation() {
    let store = hierarchical_store();

    let missing_cx = BudgetedProjectionInput::new(id("space-h"), 2).in_complex(id("cx-missing"));
    assert_eq!(
        project_budgeted_in(&store, &missing_cx)
            .expect_err("missing complex")
            .code(),
        "malformed_field"
    );

    let outside_seed = BudgetedProjectionInput::new(id("space-h"), 2)
        .in_complex(id("cx-core"))
        .with_seed_cell_ids([id("v3")]);
    assert_eq!(
        project_budgeted_in(&store, &outside_seed)
            .expect_err("seed outside complex")
            .code(),
        "malformed_field"
    );

    let bad_json = serde_json::json!({
        "space_id": "space-h",
        "relation_types": ["  "],
        "direction": "both",
        "item_budget": 2
    });
    assert!(serde_json::from_value::<BudgetedProjectionInput>(bad_json).is_err());

    let missing_space = BudgetedProjectionInput::new(id("space-missing"), 2);
    assert_eq!(
        project_budgeted_in(&store, &missing_space)
            .expect_err("missing space")
            .code(),
        "malformed_field"
    );

    let zero_depth = BudgetedProjectionInput::new(id("space-h"), 2)
        .with_seed_cell_ids([id("v0")])
        .with_max_depth(0);
    let zero_report = project_budgeted_in(&store, &zero_depth).expect("zero depth");
    assert_eq!(zero_report.eligible_cell_count, 1);
    assert_eq!(zero_report.included_cell_ids, vec![id("v0")]);
    assert!(zero_report.entries[0].is_boundary);
    assert_eq!(zero_report.entries[0].depth, Some(0));
}

#[test]
fn filters_by_cell_type_context_and_dimension_zoom_with_exact_loss_metrics() {
    let mut store = hierarchical_store();
    store
        .insert_cell(Cell::new(id("stub0"), id("space-h"), 0, "unresolved"))
        .expect("stub");
    store
        .insert_cell(
            Cell::new(id("ctx_cell"), id("space-h"), 0, "atom").with_context(id("ctx:prod")),
        )
        .expect("ctx cell");

    let no_stubs = BudgetedProjectionInput::new(id("space-h"), 20)
        .with_excluded_cell_type("unresolved")
        .expect("exclude");
    let no_stubs_report = project_budgeted_in(&store, &no_stubs).expect("no stubs");
    assert!(!no_stubs_report.included_cell_ids.contains(&id("stub0")));
    assert_eq!(no_stubs_report.omitted_count, 0);
    assert_eq!(no_stubs_report.coverage_ratio, 1.0);

    let zoom_high = BudgetedProjectionInput::new(id("space-h"), 10)
        .with_min_dimension(1)
        .with_max_dimension(2);
    let zoom_report = project_budgeted_in(&store, &zoom_high).expect("zoom");
    assert_eq!(zoom_report.eligible_cell_count, 2);
    assert_eq!(zoom_report.included_cell_ids, vec![id("face0"), id("e01")]);

    let by_ctx = BudgetedProjectionInput::new(id("space-h"), 10)
        .with_allowed_cell_type("atom")
        .expect("allowed")
        .with_allowed_context_id(id("ctx:prod"));
    let ctx_report = project_budgeted_in(&store, &by_ctx).expect("ctx report");
    assert_eq!(ctx_report.eligible_cell_count, 1);
    assert_eq!(ctx_report.included_cell_ids, vec![id("ctx_cell")]);
}
