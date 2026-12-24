use super::*;
use higher_graphen_core::Id;
use std::collections::BTreeMap;

fn id(s: &str) -> Id {
    Id::new(s).expect("valid id")
}

#[test]
fn sheaf_cohomology_separates_consistent_and_frustrated_triangles() {
    let consistent = CellularSheaf {
        space_id: id("space:s"),
        vertex_stalk_dims: BTreeMap::from([(id("u"), 1), (id("v"), 1), (id("w"), 1)]),
        edge_stalk_dims: BTreeMap::from([(id("e1"), 1), (id("e2"), 1), (id("e3"), 1)]),
        restrictions: vec![
            EdgeRestriction {
                edge_id: id("e1"),
                from_vertex: id("u"),
                to_vertex: id("v"),
                from_matrix: vec![vec![1]],
                to_matrix: vec![vec![1]],
            },
            EdgeRestriction {
                edge_id: id("e2"),
                from_vertex: id("v"),
                to_vertex: id("w"),
                from_matrix: vec![vec![1]],
                to_matrix: vec![vec![1]],
            },
            EdgeRestriction {
                edge_id: id("e3"),
                from_vertex: id("w"),
                to_vertex: id("u"),
                from_matrix: vec![vec![1]],
                to_matrix: vec![vec![1]],
            },
        ],
    };
    let rep = analyze_sheaf_cohomology(&consistent).unwrap();
    assert_eq!(rep.h0_dimension, 1);
    assert_eq!(rep.h1_dimension, 1); // cycle on constant sheaf over F_2 has rank 2, 3-2=1
    assert!(!rep.minimal_frustrated_cycles.is_empty());

    let energy_zero = evaluate_sheaf_laplacian_energy(
        &consistent,
        &BTreeMap::from([
            (id("u"), vec![2.0]),
            (id("v"), vec![2.0]),
            (id("w"), vec![2.0]),
        ]),
    )
    .unwrap();
    assert!(energy_zero.total_energy.abs() < 1e-12);

    let energy_bad = evaluate_sheaf_laplacian_energy(
        &consistent,
        &BTreeMap::from([
            (id("u"), vec![1.0]),
            (id("v"), vec![2.0]),
            (id("w"), vec![2.0]),
        ]),
    )
    .unwrap();
    assert!((energy_bad.total_energy - 2.0).abs() < 1e-12);
}
