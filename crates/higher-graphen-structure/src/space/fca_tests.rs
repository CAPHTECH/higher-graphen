use super::*;
use std::collections::{BTreeMap, BTreeSet};

fn id(s: &str) -> Id {
    Id::new(s).expect("valid id")
}

#[test]
fn concept_lattice_discovers_duplicate_responsibilities_and_hasse_order() {
    let mut map = BTreeMap::new();
    map.insert(id("fn:a"), BTreeSet::from([id("db:r"), id("db:w")]));
    map.insert(id("fn:b"), BTreeSet::from([id("db:r"), id("db:w")]));
    map.insert(id("fn:c"), BTreeSet::from([id("db:r")]));
    map.insert(id("fn:d"), BTreeSet::from([id("db:w")]));
    let ctx = FormalContext::new(map);
    let rep = compute_concept_lattice(&ctx, 64).unwrap();
    assert!(!rep.truncated);
    assert_eq!(rep.object_equivalence_groups.len(), 1);
    assert_eq!(
        rep.object_equivalence_groups[0].members,
        vec![id("fn:a"), id("fn:b")]
    );
    assert_eq!(
        rep.object_equivalence_groups[0].shared_signature,
        vec![id("db:r"), id("db:w")]
    );
    assert_eq!(rep.concepts.len(), 4);
    assert_eq!(rep.hasse_edges.len(), 4);
}
