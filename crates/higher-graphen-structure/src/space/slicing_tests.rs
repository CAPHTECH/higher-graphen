use super::*;
use crate::space::{Cell, InMemorySpaceStore, Incidence, Space, SpaceWriter};

fn id(s: &str) -> Id {
    Id::new(s).expect("valid id")
}

#[test]
fn post_dominator_slice_and_noninterference_work_end_to_end() {
    let mut store = InMemorySpaceStore::new();
    let sp = id("space:s");
    store.create_space(Space::new(sp.clone(), "s")).unwrap();
    for name in ["entry", "branch_a", "branch_b", "san", "sink"] {
        store
            .insert_cell(Cell::new(id(name), sp.clone(), 0, "fn"))
            .unwrap();
    }
    for (eid, from, to) in [
        ("e1", "entry", "branch_a"),
        ("e2", "entry", "branch_b"),
        ("e3", "branch_a", "san"),
        ("e4", "san", "sink"),
        ("e5", "branch_b", "sink"),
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
    let rels = vec!["calls".to_owned()];
    let pdom = compute_post_dominators_in(&store, &sp, &[id("entry")], &rels, 32).unwrap();
    assert_eq!(pdom.exit_cell_ids, vec![id("sink")]);
    assert_eq!(
        pdom.immediate_post_dominators.get(&id("entry")),
        Some(&id("sink"))
    );

    let slice = compute_backward_slice_in(&store, &sp, &[id("sink")], &rels, 32).unwrap();
    assert!(slice.slice_cell_ids.contains(&id("entry")));

    let violated = check_noninterference_in(
        &store,
        &sp,
        &[id("entry")],
        &[id("sink")],
        &[id("san")],
        &rels,
        32,
    )
    .unwrap();
    assert_eq!(violated.status, NoninterferenceStatus::Violated);
    assert_eq!(
        violated.witness_paths[0],
        vec![id("entry"), id("branch_b"), id("sink")]
    );

    let safe = check_noninterference_in(
        &store,
        &sp,
        &[id("entry")],
        &[id("sink")],
        &[id("san"), id("branch_b")],
        &rels,
        32,
    )
    .unwrap();
    assert_eq!(safe.status, NoninterferenceStatus::Verified);
}
