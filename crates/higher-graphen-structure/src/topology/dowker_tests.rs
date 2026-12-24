use super::dowker::*;
use crate::space::FormalContext;
use higher_graphen_core::Id;
use std::collections::{BTreeMap, BTreeSet};

fn id(s: &str) -> Id {
    Id::new(s).expect("valid id")
}

#[test]
fn dowker_distinguishes_filled_triangle_from_hollow_leaky_ring() {
    let filled_ctx = FormalContext::new(BTreeMap::from([
        (id("a"), BTreeSet::from([id("shared")])),
        (id("b"), BTreeSet::from([id("shared")])),
        (id("c"), BTreeSet::from([id("shared")])),
    ]));
    let filled = analyze_dowker_complex(&DowkerInput {
        context: filled_ctx,
        max_objects: 32,
        max_simplices: 64,
    })
    .unwrap();
    assert_eq!(filled.triangle_count, 1);
    assert_eq!(filled.betti_0, 1);
    assert_eq!(filled.betti_1, 0);
    assert!(filled.leaky_cycle_witnesses.is_empty());

    let hollow_ctx = FormalContext::new(BTreeMap::from([
        (id("a"), BTreeSet::from([id("x"), id("y")])),
        (id("b"), BTreeSet::from([id("y"), id("z")])),
        (id("c"), BTreeSet::from([id("z"), id("x")])),
    ]));
    let hollow = analyze_dowker_complex(&DowkerInput {
        context: hollow_ctx,
        max_objects: 32,
        max_simplices: 64,
    })
    .unwrap();
    assert_eq!(hollow.triangle_count, 0);
    assert_eq!(hollow.betti_1, 1);
    assert_eq!(hollow.leaky_cycle_witnesses.len(), 1);
}
