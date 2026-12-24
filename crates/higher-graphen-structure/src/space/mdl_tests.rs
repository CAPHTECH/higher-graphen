use super::*;
use crate::space::{Cell, InMemorySpaceStore, Incidence, IncidenceOrientation, Space, SpaceWriter};

fn id(s: &str) -> Id {
    Id::new(s).expect("valid id")
}

#[test]
fn mdl_summarizes_biclique_with_strict_compression() {
    let mut store = InMemorySpaceStore::new();
    let sp = id("space:s");
    store.create_space(Space::new(sp.clone(), "s")).unwrap();
    for name in ["a1", "a2", "a3", "b1", "b2", "b3"] {
        store
            .insert_cell(Cell::new(id(name), sp.clone(), 0, "fn"))
            .unwrap();
    }
    let mut idx = 0;
    for a in ["a1", "a2", "a3"] {
        for b in ["b1", "b2", "b3"] {
            store
                .insert_incidence(Incidence::new(
                    id(&format!("e{idx}")),
                    sp.clone(),
                    id(a),
                    id(b),
                    "calls",
                    IncidenceOrientation::Directed,
                ))
                .unwrap();
            idx += 1;
        }
    }
    let rep = summarize_graph_mdl_in(
        &store,
        &MdlSummaryInput {
            space_id: sp,
            seed_cell_ids: vec![id("a1")],
            relation_types: vec!["calls".to_owned()],
            max_cells: 32,
            max_supernodes: 2,
            max_merges: 16,
        },
    )
    .unwrap();
    assert!(rep.exact_reconstruction);
    assert!(rep.supernodes.len() <= 2);
    assert!(rep.bits_after <= rep.bits_before);
}
