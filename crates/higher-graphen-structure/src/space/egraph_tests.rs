use super::egraph::*;
use higher_graphen_core::Id;
use std::collections::BTreeMap;

fn id(s: &str) -> Id {
    Id::new(s).expect("valid id")
}

#[test]
fn egraph_congruence_closure_merges_equivalent_parents() {
    let mut eg = EGraph::new();
    let a = eg.add_enode("a", Vec::new());
    let b = eg.add_enode("b", Vec::new());
    let fa = eg.add_enode("f", vec![a]);
    let fb = eg.add_enode("f", vec![b]);
    assert_ne!(eg.find(fa), eg.find(fb));

    eg.union(a, b);
    eg.rebuild();
    assert_eq!(eg.find(fa), eg.find(fb));
}

#[test]
fn quotient_space_detects_structural_clone_groups() {
    let mut sigs = BTreeMap::new();
    sigs.insert(id("fn:x"), ("fn".to_owned(), vec![id("db:r"), id("db:w")]));
    sigs.insert(id("fn:y"), ("fn".to_owned(), vec![id("db:r"), id("db:w")]));
    sigs.insert(id("fn:z"), ("fn".to_owned(), vec![id("db:r")]));
    let rep = compute_quotient_from_signatures(&sigs, &[]);
    assert_eq!(rep.original_cell_count, 3);
    assert_eq!(rep.quotient_cell_count, 2);
    assert_eq!(rep.collapsed_cell_count, 1);
    assert_eq!(rep.clone_groups, vec![vec![id("fn:x"), id("fn:y")]]);
}
