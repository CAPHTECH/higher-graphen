use super::*;

fn id(s: &str) -> Id {
    Id::new(s).expect("valid id")
}

#[test]
fn equijoin_delta_matches_full_recomputation() {
    let a = ZSet::from_iter_weights([((id("x"), id("k1")), 1), ((id("y"), id("k2")), 1)]);
    let b = ZSet::from_iter_weights([((id("k1"), id("p")), 1), ((id("k2"), id("q")), 1)]);
    let da = ZSet::from_iter_weights([((id("z"), id("k1")), 1), ((id("y"), id("k2")), -1)]);
    let db = ZSet::from_iter_weights([((id("k1"), id("r")), 1)]);

    let before = equijoin(&a, &b, |r| r.1.clone(), |r| r.0.clone());
    let delta = equijoin_delta(&a, &da, &b, &db, |r| r.1.clone(), |r| r.0.clone());
    let after_full = equijoin(&a.add(&da), &b.add(&db), |r| r.1.clone(), |r| r.0.clone());
    assert_eq!(before.add(&delta), after_full);
}

#[test]
fn incremental_transitive_closure_matches_rebuild_across_inserts_and_deletes() {
    let mut tc = IncrementalTransitiveClosure::from_edges(
        4,
        [(id("a"), id("b")), (id("b"), id("c")), (id("c"), id("d"))],
    );
    assert!(tc.is_reachable(&id("a"), &id("d")));

    let del = ZSet::singleton((id("b"), id("c")), -1);
    let changed = tc.apply_edge_delta(&del);
    assert!(changed.contains(&(id("a"), id("d"))));
    assert!(!tc.is_reachable(&id("a"), &id("d")));

    let rebuilt =
        IncrementalTransitiveClosure::from_edges(4, [(id("a"), id("b")), (id("c"), id("d"))]);
    assert_eq!(tc.reach_counts, rebuilt.reach_counts);

    let add_alt = ZSet::singleton((id("b"), id("d")), 1);
    tc.apply_edge_delta(&add_alt);
    assert!(tc.is_reachable(&id("a"), &id("d")));
}
