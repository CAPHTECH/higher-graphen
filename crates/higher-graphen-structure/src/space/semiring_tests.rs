use super::*;
use crate::space::{Cell, InMemorySpaceStore, Space, SpaceWriter};

fn id(s: &str) -> Id {
    Id::new(s).expect("valid id")
}

#[test]
fn tropical_viterbi_and_why_provenance_agree_on_diamond() {
    let mut store = InMemorySpaceStore::new();
    let sp = id("space:s");
    store.create_space(Space::new(sp.clone(), "s")).unwrap();
    for name in ["a", "b", "c", "d"] {
        store
            .insert_cell(Cell::new(id(name), sp.clone(), 0, "fn"))
            .unwrap();
    }
    for (eid, from, to, conf) in [
        ("e1", "a", "b", 0.9),
        ("e2", "b", "d", 0.8),
        ("e3", "a", "c", 0.5),
        ("e4", "c", "d", 0.5),
    ] {
        store
            .insert_incidence(
                Incidence::new(
                    id(eid),
                    sp.clone(),
                    id(from),
                    id(to),
                    "calls",
                    IncidenceOrientation::Directed,
                )
                .with_weight(conf),
            )
            .unwrap();
    }
    let input = SemiringPathInput {
        space_id: sp,
        seed_cell_ids: vec![id("a")],
        relation_types: vec!["calls".to_owned()],
        direction: TraversalDirection::Outgoing,
        max_depth: 4,
        max_cells: 32,
    };

    let trop = solve_semiring_paths_in(&store, &input, |e| {
        TropicalWeight(Some(if e.id == id("e1") { 5 } else { 1 }))
    })
    .unwrap();
    assert!(trop.converged);
    assert_eq!(trop.values.get(&id("d")), Some(&TropicalWeight(Some(2))));

    let conf = solve_semiring_paths_in(&store, &input, |e| {
        ConfidenceWeight::from_f64(e.weight.unwrap_or(1.0))
    })
    .unwrap();
    assert!((conf.values.get(&id("d")).unwrap().as_f64() - 0.72).abs() < 1e-4);

    let why =
        solve_semiring_paths_in(&store, &input, |e| WhyProvenance::witness(e.id.clone())).unwrap();
    let d_monomials = &why.values.get(&id("d")).unwrap().monomials;
    assert_eq!(d_monomials.len(), 2);
    assert!(d_monomials.contains(&BTreeSet::from([id("e1"), id("e2")])));
    assert!(d_monomials.contains(&BTreeSet::from([id("e3"), id("e4")])));
}
