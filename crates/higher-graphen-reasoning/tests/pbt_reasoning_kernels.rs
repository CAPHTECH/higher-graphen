//! Property-based tests for HigherGraphen reasoning optimization and typed sheaf kernels.

use higher_graphen_core::{Id, ReviewStatus};
use higher_graphen_reasoning::optimization::{
    solve_pareto_optimization, solve_submodular_knapsack, Objective, ObjectiveDirection,
    OptimizationCandidate, OptimizationProblem, OptimizationStatus, SubmodularCandidate,
    SubmodularProblem,
};
use higher_graphen_reasoning::sheaf::{
    analyze_typed_effect_sheaf, EffectLayerSheafInput, TypedCallEdge, TypedNodeStalk,
    TypedSheafViolationKind, EFFECT_DB, EFFECT_IO, EFFECT_PANIC, EFFECT_UNSAFE,
};
use proptest::prelude::*;
use std::collections::{BTreeMap, BTreeSet};

fn id(s: &str) -> Id {
    Id::new(s).expect("valid id")
}

fn dominates_pair(a: (f64, f64), b: (f64, f64)) -> bool {
    let eps = 1e-12;
    a.0 >= b.0 - eps && a.1 >= b.1 - eps && (a.0 > b.0 + eps || a.1 > b.1 + eps)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    #[test]
    fn pareto_frontier_contains_no_dominated_candidates(
        raw in prop::collection::vec((-100i32..=100, -100i32..=100, any::<bool>()), 1..12),
    ) {
        let obj_a = id("obj:a");
        let obj_b = id("obj:b");
        let candidates: Vec<OptimizationCandidate> = raw
            .iter()
            .enumerate()
            .map(|(i, &(a, b, violated))| {
                let mut scores = BTreeMap::new();
                scores.insert(obj_a.clone(), a as f64);
                scores.insert(obj_b.clone(), b as f64);
                OptimizationCandidate {
                    id: id(&format!("cand:{i}")),
                    scores,
                    violated_hard_constraints: if violated { vec![id("c:hard")] } else { vec![] },
                }
            })
            .collect();
        let rep = solve_pareto_optimization(&OptimizationProblem {
            id: id("prob:pbt"),
            objectives: vec![
                Objective { id: obj_a.clone(), direction: ObjectiveDirection::Maximize, weight: 1.0, priority: 0 },
                Objective { id: obj_b.clone(), direction: ObjectiveDirection::Minimize, weight: 1.0, priority: 1 },
            ],
            candidates,
            max_selected: None,
        })
        .expect("pareto");
        prop_assert_eq!(rep.review_status, ReviewStatus::Unreviewed);
        let feasible_scores: Vec<(Id, (f64, f64))> = raw
            .iter()
            .enumerate()
            .filter(|(_, &(_, _, violated))| !violated)
            .map(|(i, &(a, b, _))| (id(&format!("cand:{i}")), (a as f64, -(b as f64))))
            .collect();
        if feasible_scores.is_empty() {
            prop_assert_eq!(rep.status, OptimizationStatus::Infeasible);
            prop_assert!(rep.pareto_frontier.is_empty());
        } else {
            prop_assert_eq!(rep.status, OptimizationStatus::Optimal);
            let frontier: BTreeSet<&Id> = rep.pareto_frontier.iter().collect();
            for (ci, si) in &feasible_scores {
                if frontier.contains(ci) {
                    for (cj, sj) in &feasible_scores {
                        if ci != cj {
                            prop_assert!(!dominates_pair(*sj, *si));
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn submodular_knapsack_respects_budget_cardinality_and_group_caps(
        specs in prop::collection::vec(
            (1u32..=10, 0u8..3, prop::collection::vec((0u8..6, 1u32..=10), 0..4)),
            0..10,
        ),
        budget in 0u32..=20,
        max_items in 0usize..=6,
        group_cap in 1usize..=3,
    ) {
        let candidates: Vec<SubmodularCandidate> = specs
            .iter()
            .enumerate()
            .map(|(i, (cost, grp, covers))| {
                let mut map = BTreeMap::new();
                for &(elem, val) in covers {
                    map.insert(id(&format!("u{elem}")), val as f64);
                }
                SubmodularCandidate {
                    id: id(&format!("s{i}")),
                    covers: map,
                    cost: *cost as f64,
                    group: Some(format!("g{grp}")),
                }
            })
            .collect();
        let mut group_caps = BTreeMap::new();
        for g in 0..3 {
            group_caps.insert(format!("g{g}"), group_cap);
        }
        let rep = solve_submodular_knapsack(&SubmodularProblem {
            candidates: candidates.clone(),
            budget: budget as f64,
            max_items: Some(max_items),
            group_caps,
        })
        .expect("submodular");
        prop_assert!(rep.total_cost <= budget as f64 + 1e-9);
        prop_assert!(rep.selected_ids.len() <= max_items);
        let by_id: BTreeMap<&Id, &SubmodularCandidate> =
            candidates.iter().map(|c| (&c.id, c)).collect();
        let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
        for sid in &rep.selected_ids {
            let cand = by_id[sid];
            let grp = cand.group.as_deref().expect("group");
            let next = counts.get(grp).copied().unwrap_or(0) + 1;
            counts.insert(grp, next);
            prop_assert!(next <= group_cap);
        }
    }

    #[test]
    fn typed_effect_sheaf_detects_leaks_layer_inversions_and_lock_cycles(
        src_layer in 0u32..4,
        dst_layer in 0u32..4,
        src_eff in 0u32..16,
        dst_eff in 0u32..16,
        allowed in 0u32..16,
        flip_locks in any::<bool>(),
    ) {
        let _ = (EFFECT_IO, EFFECT_DB, EFFECT_UNSAFE, EFFECT_PANIC);
        let src = id("fn:src");
        let dst = id("fn:dst");
        let nodes = vec![
            TypedNodeStalk {
                id: src.clone(),
                layer_rank: src_layer,
                effect_bits: src_eff,
                lock_ranks: if flip_locks { vec![1, 2] } else { vec![1] },
            },
            TypedNodeStalk {
                id: dst.clone(),
                layer_rank: dst_layer,
                effect_bits: dst_eff,
                lock_ranks: if flip_locks { vec![2, 1] } else { vec![2] },
            },
        ];
        let edges = vec![TypedCallEdge {
            edge_id: id("edge:0"),
            from: src,
            to: dst,
            allowed_effect_mask: allowed,
            requires_monotone_layer: true,
        }];
        let rep = analyze_typed_effect_sheaf(&EffectLayerSheafInput {
            space_id: id("space:sheaf"),
            nodes,
            edges,
        })
        .expect("typed sheaf");
        let has_leak = rep
            .violations
            .iter()
            .any(|v| v.kind == TypedSheafViolationKind::EffectLeak);
        let expected_leak = (dst_eff & !allowed & !src_eff) != 0;
        prop_assert_eq!(has_leak, expected_leak);
        let has_layer_inv = rep
            .violations
            .iter()
            .any(|v| v.kind == TypedSheafViolationKind::LayerInversion);
        prop_assert_eq!(has_layer_inv, src_layer > dst_layer);
        prop_assert_eq!(!rep.lock_order_cycles.is_empty(), flip_locks);
    }
}
