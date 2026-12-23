use super::*;
use crate::space::{Cell, Incidence, Space};

fn id(value: &str) -> Id {
    Id::new(value).expect("valid id")
}

fn analytics_store() -> InMemorySpaceStore {
    let mut store = InMemorySpaceStore::new();
    store
        .insert_space(Space::new(id("space-a"), "Graph analytics"))
        .expect("insert space");
    for cell_id in ["a", "b", "c", "d"] {
        store
            .insert_cell(Cell::new(id(cell_id), id("space-a"), 0, "node"))
            .expect("insert cell");
    }
    for (incidence_id, from, to) in [
        ("edge-ab", "a", "b"),
        ("edge-bc", "b", "c"),
        ("edge-cd", "c", "d"),
    ] {
        store
            .insert_incidence(Incidence::new(
                id(incidence_id),
                id("space-a"),
                id(from),
                id(to),
                "depends_on",
                IncidenceOrientation::Undirected,
            ))
            .expect("insert incidence");
    }
    store
}

#[test]
fn impact_cone_respects_seed_depth_and_reports_connectors() {
    let store = analytics_store();
    let input = GraphAnalyticsInput::new(id("space-a"))
        .with_seed_cell_ids([id("a")])
        .with_max_depth(2);

    let report = store.analyze_graph(&input).expect("analyze graph");

    assert_eq!(report.impact_cone_cell_ids, vec![id("a"), id("b"), id("c")]);
    assert_eq!(report.articulation_cell_ids, vec![id("b"), id("c")]);
    assert_eq!(
        report.bridge_incidence_ids,
        vec![id("edge-ab"), id("edge-bc"), id("edge-cd")]
    );
    assert_eq!(report.connected_components.len(), 1);
    assert_eq!(report.cut_cell_candidate_ids, vec![id("b"), id("c")]);
    assert_eq!(report.centrality_scores[0].cell_id, id("b"));
    assert_eq!(
        report.dominator_candidates,
        vec![
            GraphDominatorCandidate {
                dominator_cell_id: id("b"),
                dominated_cell_ids: vec![id("c"), id("d")],
            },
            GraphDominatorCandidate {
                dominator_cell_id: id("c"),
                dominated_cell_ids: vec![id("d")],
            },
        ]
    );

    let json = serde_json::to_string(&report).expect("serialize");
    let roundtrip: GraphAnalyticsReport = serde_json::from_str(&json).expect("deserialize");
    assert_eq!(roundtrip, report);
}

#[test]
fn relation_filter_limits_the_selected_graph_view() {
    let store = analytics_store();
    let input = GraphAnalyticsInput::new(id("space-a"))
        .with_seed_cell_ids([id("a")])
        .with_relation_type("other")
        .expect("valid relation type");

    let report = store.analyze_graph(&input).expect("analyze graph");

    assert_eq!(report.impact_cone_cell_ids, vec![id("a")]);
    assert_eq!(report.connected_components.len(), 4);
    assert!(report.articulation_cell_ids.is_empty());
    assert!(report.bridge_incidence_ids.is_empty());
}

#[test]
fn strongly_connected_components_group_mutually_reachable_directed_cells() {
    let mut store = InMemorySpaceStore::new();
    store
        .insert_space(Space::new(id("space-a"), "Directed graph analytics"))
        .expect("insert space");
    for cell_id in ["a", "b", "c"] {
        store
            .insert_cell(Cell::new(id(cell_id), id("space-a"), 0, "node"))
            .expect("insert cell");
    }
    for (incidence_id, from, to) in [
        ("edge-ab", "a", "b"),
        ("edge-ba", "b", "a"),
        ("edge-bc", "b", "c"),
    ] {
        store
            .insert_incidence(Incidence::new(
                id(incidence_id),
                id("space-a"),
                id(from),
                id(to),
                "flows_to",
                IncidenceOrientation::Directed,
            ))
            .expect("insert incidence");
    }
    let input = GraphAnalyticsInput::new(id("space-a"))
        .with_relation_type("flows_to")
        .expect("relation type")
        .in_direction(TraversalDirection::Outgoing);

    let report = store.analyze_graph(&input).expect("analyze graph");

    assert_eq!(
        report.strongly_connected_components,
        vec![
            GraphAnalyticsComponent {
                representative_cell_id: id("a"),
                cell_ids: vec![id("a"), id("b")],
            },
            GraphAnalyticsComponent {
                representative_cell_id: id("c"),
                cell_ids: vec![id("c")],
            },
        ]
    );
}

#[test]
fn min_cut_cell_sets_are_reported_for_two_seed_cells() {
    let store = analytics_store();
    let input = GraphAnalyticsInput::new(id("space-a")).with_seed_cell_ids([id("a"), id("d")]);

    let report = store.analyze_graph(&input).expect("analyze graph");

    assert_eq!(report.min_cut_cell_sets, vec![vec![id("b")], vec![id("c")]]);
}

#[test]
fn graph_analytics_rejects_seed_cells_outside_the_space() {
    let mut store = analytics_store();
    store
        .insert_space(Space::new(id("space-b"), "Other"))
        .expect("insert second space");
    store
        .insert_cell(Cell::new(id("outside"), id("space-b"), 0, "node"))
        .expect("insert outside cell");
    let input = GraphAnalyticsInput::new(id("space-a")).with_seed_cell_ids([id("outside")]);

    let error = store
        .analyze_graph(&input)
        .expect_err("outside seed should fail");

    assert_eq!(error.code(), "malformed_field");
}

#[test]
fn graph_analytics_deserialization_rejects_empty_relation_type() {
    let value = serde_json::json!({
        "space_id": "space-a",
        "seed_cell_ids": ["a"],
        "relation_types": ["  "],
        "direction": "both"
    });

    assert!(serde_json::from_value::<GraphAnalyticsInput>(value).is_err());
}
