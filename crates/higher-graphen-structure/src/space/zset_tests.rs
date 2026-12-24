use super::*;
use crate::space::{Cell, InMemorySpaceStore, Incidence, IncidenceOrientation, Space, SpaceWriter};

fn id(s: &str) -> Id {
    Id::new(s).expect("valid id")
}

#[test]
fn zset_satisfies_abelian_group_laws_and_incremental_parity() {
    let a = ZSet::from_iter_weights([(id("x"), 2), (id("y"), -1)]);
    let b = ZSet::from_iter_weights([(id("y"), 1), (id("z"), 3)]);
    assert!(a.add(&a.neg()).is_empty());
    assert_eq!(a.add(&b), b.add(&a));
    assert_eq!(a.sub(&b).add(&b), a);

    let mut store = InMemorySpaceStore::new();
    let sp = id("space:s");
    store.create_space(Space::new(sp.clone(), "s")).unwrap();
    for n in ["a", "b", "c"] {
        store
            .insert_cell(Cell::new(id(n), sp.clone(), 0, "fn"))
            .unwrap();
    }
    let e1 = Incidence::new(
        id("e1"),
        sp.clone(),
        id("a"),
        id("b"),
        "calls",
        IncidenceOrientation::Directed,
    );
    store.insert_incidence(e1).unwrap();

    let mut inc_view = IncrementalDegreeView::from_edges([(id("a"), id("b"), "calls".to_owned())]);
    let patch = SpacePatch::new(sp.clone()).upsert_incidence(Incidence::new(
        id("e2"),
        sp,
        id("b"),
        id("c"),
        "calls",
        IncidenceOrientation::Directed,
    ));
    let delta = patch.to_zset_delta(&store).unwrap();
    inc_view.apply_delta(&delta);
    assert_eq!(
        inc_view
            .two_hop_in_count
            .get(&id("c"))
            .copied()
            .unwrap_or(0),
        1
    );

    let rebuilt = IncrementalDegreeView::from_edges([
        (id("a"), id("b"), "calls".to_owned()),
        (id("b"), id("c"), "calls".to_owned()),
    ]);
    assert_eq!(inc_view, rebuilt);

    // Inverse delta restores exact initial state.
    let inv = SpacePatchZSetDelta {
        cell_delta: delta.cell_delta.neg(),
        incidence_delta: delta.incidence_delta.neg(),
    };
    inc_view.apply_delta(&inv);
    assert_eq!(
        inc_view
            .two_hop_in_count
            .get(&id("c"))
            .copied()
            .unwrap_or(0),
        0
    );
}
