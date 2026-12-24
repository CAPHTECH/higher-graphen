use super::*;
use crate::space::{Cell, InMemorySpaceStore, Incidence, Space, SpaceWriter};

fn id(s: &str) -> Id {
    Id::new(s).expect("valid id")
}

fn build_diamond_store() -> InMemorySpaceStore {
    let mut store = InMemorySpaceStore::new();
    let sp = id("space:s");
    store.create_space(Space::new(sp.clone(), "s")).unwrap();
    for name in ["a", "b", "c", "d"] {
        store
            .insert_cell(Cell::new(id(name), sp.clone(), 0, "node"))
            .unwrap();
    }
    for (eid, from, to) in [
        ("e1", "a", "b"),
        ("e2", "a", "c"),
        ("e3", "b", "d"),
        ("e4", "c", "d"),
    ] {
        store
            .insert_incidence(Incidence::new(
                id(eid),
                sp.clone(),
                id(from),
                id(to),
                "calls",
                IncidenceOrientation::Directed,
            ))
            .unwrap();
    }
    store
}

#[test]
fn local_ppr_ranks_direct_and_multi_path_neighbors_deterministically() {
    let store = build_diamond_store();
    let input = LocalPprInput::new(id("space:s"), [id("d")])
        .in_direction(TraversalDirection::Incoming)
        .with_params(0.2, 1e-4);
    let r1 = local_ppr_in(&store, &input).unwrap();
    let r2 = local_ppr_in(&store, &input).unwrap();
    assert_eq!(r1, r2);
    assert!(!r1.scores.is_empty());
    assert_eq!(r1.scores[0].cell_id, id("d"));
    let mass: f64 = r1.scores.iter().map(|s| s.score).sum::<f64>() + r1.residual_mass;
    assert!((mass - 1.0).abs() < 1e-6);
}

#[test]
fn effective_resistance_matches_diamond_parallel_circuit_value() {
    let store = build_diamond_store();
    let input = EffectiveResistanceInput::new(id("space:s"), [id("a")], [id("d")]);
    let report = effective_resistance_in(&store, &input).unwrap();
    assert_eq!(report.pair_resistances.len(), 1);
    let pair = &report.pair_resistances[0];
    assert!(pair.connected);
    // Two parallel branches of length 2: (1/2 + 1/2)^(-1) = 1.0.
    assert!(
        (pair.resistance - 1.0).abs() < 1e-3,
        "got {}",
        pair.resistance
    );
}

#[test]
fn hodge_decomposition_produces_orthogonal_components() {
    let input = HodgeDecompositionInput {
        cell_ids_0: vec![id("v0"), id("v1"), id("v2"), id("v3")],
        edges_1: vec![
            OrientedEdge {
                edge_id: id("e01"),
                from_idx: 0,
                to_idx: 1,
            },
            OrientedEdge {
                edge_id: id("e12"),
                from_idx: 1,
                to_idx: 2,
            },
            OrientedEdge {
                edge_id: id("e20"),
                from_idx: 2,
                to_idx: 0,
            },
            OrientedEdge {
                edge_id: id("e23"),
                from_idx: 2,
                to_idx: 3,
            },
            OrientedEdge {
                edge_id: id("e30"),
                from_idx: 3,
                to_idx: 0,
            },
        ],
        // Only fill triangle (0,1,2); leave cycle (0,2,3) unfilled to create harmonic flow.
        faces_2: vec![OrientedFace {
            face_id: id("f012"),
            boundary_edges: vec![(0, 1), (1, 1), (2, 1)],
        }],
        edge_flow: vec![1.0, 1.0, 1.0, 0.5, 0.5],
        max_iterations: 200,
        tolerance: 1e-9,
    };
    let rep = hodge_decompose_1_chains(&input).unwrap();
    let dot_gc: f64 = rep
        .gradient_flow
        .iter()
        .zip(&rep.curl_flow)
        .map(|(a, b)| a * b)
        .sum();
    let dot_gh: f64 = rep
        .gradient_flow
        .iter()
        .zip(&rep.harmonic_flow)
        .map(|(a, b)| a * b)
        .sum();
    let dot_ch: f64 = rep
        .curl_flow
        .iter()
        .zip(&rep.harmonic_flow)
        .map(|(a, b)| a * b)
        .sum();
    assert!(dot_gc.abs() < 1e-6, "g.c = {dot_gc}");
    assert!(dot_gh.abs() < 1e-6, "g.h = {dot_gh}");
    assert!(dot_ch.abs() < 1e-6, "c.h = {dot_ch}");
    assert!(rep.curl_energy > 0.1);
    assert!(rep.harmonic_energy > 0.05);
}
