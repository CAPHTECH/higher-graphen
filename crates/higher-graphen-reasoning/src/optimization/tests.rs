use super::*;
use crate::uncertainty::{ObservationAction, UncertaintyMeasure, UncertaintyState};
use higher_graphen_core::{Confidence, Id};
use std::collections::{BTreeMap, BTreeSet};

fn id(s: &str) -> Id {
    Id::new(s).expect("valid id")
}

#[test]
fn pareto_filters_dominated_candidates_and_respects_hard_constraints() {
    let prob = OptimizationProblem {
        id: id("opt:test"),
        objectives: vec![
            Objective {
                id: id("cov"),
                direction: ObjectiveDirection::Maximize,
                weight: 1.0,
                priority: 0,
            },
            Objective {
                id: id("cost"),
                direction: ObjectiveDirection::Minimize,
                weight: 1.0,
                priority: 1,
            },
        ],
        candidates: vec![
            OptimizationCandidate {
                id: id("a"),
                scores: BTreeMap::from([(id("cov"), 10.0), (id("cost"), 2.0)]),
                violated_hard_constraints: vec![],
            },
            OptimizationCandidate {
                id: id("b"),
                scores: BTreeMap::from([(id("cov"), 8.0), (id("cost"), 3.0)]),
                violated_hard_constraints: vec![],
            },
            OptimizationCandidate {
                id: id("c"),
                scores: BTreeMap::from([(id("cov"), 15.0), (id("cost"), 5.0)]),
                violated_hard_constraints: vec![],
            },
            OptimizationCandidate {
                id: id("bad"),
                scores: BTreeMap::from([(id("cov"), 99.0), (id("cost"), 0.1)]),
                violated_hard_constraints: vec![id("hc:1")],
            },
        ],
        max_selected: None,
    };
    let rep = solve_pareto_optimization(&prob).unwrap();
    assert_eq!(rep.status, OptimizationStatus::Optimal);
    assert_eq!(rep.pareto_frontier, vec![id("a"), id("c")]);
    assert_eq!(rep.dominated_candidate_ids, vec![id("b")]);
    assert_eq!(rep.violated_constraint_ids, vec![id("hc:1")]);
}

#[test]
fn hitting_set_and_submodular_knapsack_find_optimal_covers() {
    let hs = solve_minimum_hitting_set(&HittingSetProblem {
        universe_sets: vec![
            BTreeSet::from([id("x"), id("y")]),
            BTreeSet::from([id("y"), id("z")]),
        ],
        element_costs: BTreeMap::new(),
        max_nodes: 128,
    })
    .unwrap();
    assert!(hs.exact);
    assert_eq!(hs.selected_ids, vec![id("y")]);

    let sub = solve_submodular_knapsack(&SubmodularProblem {
        candidates: vec![
            SubmodularCandidate {
                id: id("t1"),
                covers: BTreeMap::from([(id("u1"), 1.0), (id("u2"), 1.0)]),
                cost: 1.0,
                group: Some("f1".into()),
            },
            SubmodularCandidate {
                id: id("t2"),
                covers: BTreeMap::from([(id("u1"), 1.0), (id("u3"), 1.0)]),
                cost: 1.0,
                group: Some("f1".into()),
            },
            SubmodularCandidate {
                id: id("t3"),
                covers: BTreeMap::from([(id("u3"), 1.0)]),
                cost: 1.0,
                group: Some("f2".into()),
            },
        ],
        budget: 2.0,
        max_items: Some(2),
        group_caps: BTreeMap::from([("f1".into(), 1)]),
    })
    .unwrap();
    assert_eq!(sub.selected_ids, vec![id("t1"), id("t3")]);
    assert!((sub.total_gain - 3.0).abs() < 1e-9);
}

#[test]
fn submodular_knapsack_singleton_fallback_respects_zero_limits() {
    let cand = SubmodularCandidate {
        id: id("t1"),
        covers: BTreeMap::from([(id("u1"), 5.0)]),
        cost: 1.0,
        group: Some("g0".into()),
    };
    let zero_items = solve_submodular_knapsack(&SubmodularProblem {
        candidates: vec![cand.clone()],
        budget: 10.0,
        max_items: Some(0),
        group_caps: BTreeMap::new(),
    })
    .unwrap();
    assert!(zero_items.selected_ids.is_empty());

    let zero_group = solve_submodular_knapsack(&SubmodularProblem {
        candidates: vec![cand],
        budget: 10.0,
        max_items: Some(1),
        group_caps: BTreeMap::from([("g0".into(), 0)]),
    })
    .unwrap();
    assert!(zero_group.selected_ids.is_empty());
}

#[test]
fn batch_voi_picks_non_redundant_observations() {
    let states = vec![
        UncertaintyState::new(
            id("c1"),
            Confidence::new(0.5).unwrap(),
            Confidence::new(0.5).unwrap(),
            UncertaintyMeasure::BinaryEntropy,
        ),
        UncertaintyState::new(
            id("c2"),
            Confidence::new(0.5).unwrap(),
            Confidence::new(0.5).unwrap(),
            UncertaintyMeasure::BinaryEntropy,
        ),
    ];
    let a1 = ObservationAction::new(id("a1"), [id("c1")], "read", 1.0)
        .unwrap()
        .with_expected_posterior_confidence(Confidence::new(0.95).unwrap());
    let a2 = ObservationAction::new(id("a2"), [id("c1")], "read", 1.0)
        .unwrap()
        .with_expected_posterior_confidence(Confidence::new(0.90).unwrap());
    let a3 = ObservationAction::new(id("a3"), [id("c2")], "read", 1.0)
        .unwrap()
        .with_expected_posterior_confidence(Confidence::new(0.95).unwrap());
    let rep = plan_batch_voi(&states, &[a1, a2, a3], 2.0, 2).unwrap();
    assert_eq!(rep.steps.len(), 2);
    assert!(rep.remaining_claim_ids.is_empty());
}
