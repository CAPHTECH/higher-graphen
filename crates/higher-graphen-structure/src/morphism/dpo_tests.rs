use super::*;
use crate::space::{Cell, InMemorySpaceStore, Incidence, IncidenceOrientation, Space, SpaceWriter};

fn id(s: &str) -> Id {
    Id::new(s).expect("valid id")
}

#[test]
fn dpo_enforces_gluing_condition_and_detects_critical_pair_conflicts() {
    let mut store = InMemorySpaceStore::new();
    let sp = id("space:s");
    store.create_space(Space::new(sp.clone(), "s")).unwrap();
    store
        .insert_cell(Cell::new(id("a"), sp.clone(), 0, "fn"))
        .unwrap();
    store
        .insert_cell(Cell::new(id("b"), sp.clone(), 0, "fn"))
        .unwrap();
    store
        .insert_incidence(Incidence::new(
            id("e1"),
            sp.clone(),
            id("a"),
            id("b"),
            "calls",
            IncidenceOrientation::Directed,
        ))
        .unwrap();

    let bad = DpoRule {
        id: id("r:bad"),
        space_id: sp.clone(),
        delete_cell_ids: vec![id("b")],
        preserve_cell_ids: Vec::new(),
        add_cells: Vec::new(),
        delete_incidence_ids: Vec::new(),
        preserve_incidence_ids: Vec::new(),
        add_incidences: Vec::new(),
    };
    let rep_bad = evaluate_dpo_rule_in(&store, &bad).unwrap();
    assert!(!rep_bad.applicable);
    assert_eq!(
        rep_bad.obstructions[0].kind,
        DpoObstructionKind::DanglingIncidence
    );

    let add_caller = DpoRule {
        id: id("r:add"),
        space_id: sp.clone(),
        delete_cell_ids: Vec::new(),
        preserve_cell_ids: vec![id("b")],
        add_cells: vec![Cell::new(id("c"), sp.clone(), 0, "fn")],
        delete_incidence_ids: Vec::new(),
        preserve_incidence_ids: Vec::new(),
        add_incidences: vec![Incidence::new(
            id("e2"),
            sp,
            id("c"),
            id("b"),
            "calls",
            IncidenceOrientation::Directed,
        )],
    };
    let pi = check_parallel_independence(&bad, &add_caller);
    assert!(!pi.parallel_independent);
    assert!(pi
        .conflicts
        .iter()
        .any(|c| c.kind == CriticalPairConflictKind::DanglingCreation));
    assert!(pi
        .conflicts
        .iter()
        .any(|c| c.kind == CriticalPairConflictKind::DeleteUseCell));
}
