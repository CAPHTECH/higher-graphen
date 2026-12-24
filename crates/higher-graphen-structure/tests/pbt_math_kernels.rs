//! Property-based tests for HigherGraphen structure mathematical kernels.

use higher_graphen_core::{Id, ReviewStatus};
use higher_graphen_structure::space::{
    analyze_cochange_hypergraph, equijoin, equijoin_delta, hodge_decompose_1_chains,
    summarize_graph_mdl_in, Cell, CochangeInput, CommitHyperedge, EGraph, FormalContext,
    HodgeDecompositionInput, InMemorySpaceStore, Incidence, IncidenceOrientation,
    IncrementalTransitiveClosure, MdlSummaryInput, OrientedEdge, Space, SpaceWriter, ZSet,
};
use higher_graphen_structure::topology::{analyze_dowker_complex, DowkerInput};
use proptest::prelude::*;
use std::collections::{BTreeMap, BTreeSet};

fn id(s: &str) -> Id {
    Id::new(s).expect("valid id")
}

fn zset_strategy() -> impl Strategy<Value = ZSet<u8>> {
    prop::collection::vec((0u8..12, -5i64..=5), 0..24).prop_map(ZSet::from_iter_weights)
}

fn edge_pair_strategy() -> impl Strategy<Value = Vec<(u8, u8)>> {
    prop::collection::vec((0u8..6, 0u8..6), 0..16)
}

fn edge_delta_strategy() -> impl Strategy<Value = Vec<((u8, u8), i64)>> {
    prop::collection::vec(((0u8..6, 0u8..6), -2i64..=2), 0..10)
}

fn build_mdl_store(n: usize, edges: &[(usize, usize)]) -> (InMemorySpaceStore, Id) {
    let mut store = InMemorySpaceStore::new();
    let sp = id("space:mdl");
    store
        .create_space(Space::new(sp.clone(), "mdl"))
        .expect("space");
    for i in 0..n {
        store
            .insert_cell(Cell::new(id(&format!("c{i}")), sp.clone(), 0, "node"))
            .expect("cell");
    }
    let unique: BTreeSet<(usize, usize)> = edges
        .iter()
        .copied()
        .filter(|&(u, v)| u != v && u < n && v < n)
        .collect();
    for (idx, (u, v)) in unique.into_iter().enumerate() {
        let inc = Incidence::new(
            id(&format!("e{idx}")),
            sp.clone(),
            id(&format!("c{u}")),
            id(&format!("c{v}")),
            "calls",
            IncidenceOrientation::Directed,
        );
        store.insert_incidence(inc).expect("incidence");
    }
    (store, sp)
}

fn expected_dowker_simplices(ctx: &FormalContext) -> (usize, usize) {
    let objs = &ctx.objects;
    let attrs: Vec<&BTreeSet<Id>> = objs.iter().map(|o| &ctx.incidences[o]).collect();
    let mut edge_count = 0usize;
    let mut tri_count = 0usize;
    for i in 0..attrs.len() {
        for j in (i + 1)..attrs.len() {
            if !attrs[i].is_disjoint(attrs[j]) {
                edge_count += 1;
                tri_count += count_shared_triples(&attrs, i, j);
            }
        }
    }
    (edge_count, tri_count)
}

fn count_shared_triples(attrs: &[&BTreeSet<Id>], i: usize, j: usize) -> usize {
    let mut tris = 0usize;
    for k in (j + 1)..attrs.len() {
        let shares_all = attrs[i]
            .iter()
            .any(|x| attrs[j].contains(x) && attrs[k].contains(x));
        if shares_all {
            tris += 1;
        }
    }
    tris
}

fn reconstruct_mdl_edges(
    rep: &higher_graphen_structure::space::MdlSummaryReport,
) -> BTreeSet<(Id, Id)> {
    let mut reconstructed = BTreeSet::new();
    let mut members: BTreeMap<&Id, &[Id]> = BTreeMap::new();
    for sn in &rep.supernodes {
        members.insert(&sn.id, &sn.member_cell_ids);
    }
    for se in &rep.super_edges {
        for u in members[&se.from_supernode] {
            for v in members[&se.to_supernode] {
                if u != v {
                    reconstructed.insert((u.clone(), v.clone()));
                }
            }
        }
    }
    for corr in &rep.positive_corrections {
        reconstructed.insert((corr.from_cell.clone(), corr.to_cell.clone()));
    }
    for corr in &rep.negative_corrections {
        reconstructed.remove(&(corr.from_cell.clone(), corr.to_cell.clone()));
    }
    reconstructed
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    #[test]
    fn zset_forms_abelian_group(
        a in zset_strategy(),
        b in zset_strategy(),
        c in zset_strategy(),
        k in -3i64..=3,
    ) {
        let zero = ZSet::<u8>::empty();
        prop_assert_eq!(a.add(&zero), a.clone());
        prop_assert_eq!(a.add(&b), b.add(&a));
        prop_assert_eq!(a.add(&b).add(&c), a.add(&b.add(&c)));
        prop_assert_eq!(a.add(&a.neg()), zero);
        prop_assert_eq!(a.sub(&b), a.add(&b.neg()));
        prop_assert_eq!(a.add(&b).scale(k), a.scale(k).add(&b.scale(k)));
        for (_, w) in a.iter() {
            prop_assert_ne!(w, 0);
        }
    }

    #[test]
    fn dbsp_equijoin_delta_satisfies_bilinear_identity(
        a_items in prop::collection::vec((0u8..5, 0u8..4, -2i64..=2), 0..12),
        da_items in prop::collection::vec((0u8..5, 0u8..4, -2i64..=2), 0..8),
        b_items in prop::collection::vec((0u8..4, 0u8..5, -2i64..=2), 0..12),
        db_items in prop::collection::vec((0u8..4, 0u8..5, -2i64..=2), 0..8),
    ) {
        let a = ZSet::from_iter_weights(a_items.into_iter().map(|(x, y, w)| ((x, y), w)));
        let da = ZSet::from_iter_weights(da_items.into_iter().map(|(x, y, w)| ((x, y), w)));
        let b = ZSet::from_iter_weights(b_items.into_iter().map(|(x, y, w)| ((x, y), w)));
        let db = ZSet::from_iter_weights(db_items.into_iter().map(|(x, y, w)| ((x, y), w)));

        let old_j = equijoin(&a, &b, |r| r.1, |r| r.0);
        let new_j = equijoin(&a.add(&da), &b.add(&db), |r| r.1, |r| r.0);
        let delta_j = equijoin_delta(&a, &da, &b, &db, |r| r.1, |r| r.0);
        prop_assert_eq!(old_j.add(&delta_j), new_j);
    }

    #[test]
    fn dbsp_incremental_tc_matches_full_rebuild(
        initial in edge_pair_strategy(),
        step1 in edge_delta_strategy(),
        step2 in edge_delta_strategy(),
        depth in 1usize..=4,
    ) {
        let mut inc = IncrementalTransitiveClosure::from_edges(
            depth,
            initial.into_iter().map(|(u, v)| (id(&format!("n{u}")), id(&format!("n{v}")))),
        );
        for raw in [step1, step2] {
            let delta = ZSet::from_iter_weights(
                raw.into_iter().map(|((u, v), w)| ((id(&format!("n{u}")), id(&format!("n{v}"))), w)),
            );
            inc.apply_edge_delta(&delta);
            let live_edges: Vec<(Id, Id)> = inc
                .edges
                .iter()
                .filter(|(_, w)| *w > 0)
                .flat_map(|(e, w)| std::iter::repeat_n(e.clone(), w as usize))
                .collect();
            let rebuilt = IncrementalTransitiveClosure::from_edges(depth, live_edges);
            let has_negative = inc.edges.iter().any(|(_, w)| w < 0);
            if !has_negative {
                for u in 0u8..6 {
                    let uid = id(&format!("n{u}"));
                    prop_assert_eq!(inc.reachable_from(&uid), rebuilt.reachable_from(&uid));
                }
            }
        }
    }

    #[test]
    fn egraph_equivalence_and_congruence_are_idempotent(
        unions in prop::collection::vec((0usize..5, 0usize..5), 0..10),
        parent_pairs in prop::collection::vec((0usize..5, 0usize..5), 1..6),
    ) {
        let mut eg = EGraph::new();
        let leaves: Vec<_> = (0..5).map(|i| eg.add_enode(format!("x{i}"), vec![])).collect();
        let parents: Vec<_> = parent_pairs
            .iter()
            .map(|&(a, b)| eg.add_enode("f", vec![leaves[a], leaves[b]]))
            .collect();
        for (a, b) in unions {
            eg.union(leaves[a], leaves[b]);
        }
        let classes_once = eg.equivalence_classes();
        eg.rebuild();
        let classes_twice = eg.equivalence_classes();
        prop_assert_eq!(classes_once, classes_twice);
        for (i, &(a1, b1)) in parent_pairs.iter().enumerate() {
            for (j, &(a2, b2)) in parent_pairs.iter().enumerate() {
                let same_a = eg.find(leaves[a1]) == eg.find(leaves[a2]);
                let same_b = eg.find(leaves[b1]) == eg.find(leaves[b2]);
                if same_a && same_b {
                    prop_assert_eq!(eg.find(parents[i]), eg.find(parents[j]));
                }
            }
        }
    }

    #[test]
    fn dowker_euler_characteristic_matches_betti_sum(
        pairs in prop::collection::vec((0u8..6, 0u8..5), 0..24),
    ) {
        let mut inc: BTreeMap<Id, BTreeSet<Id>> = BTreeMap::new();
        for (o, a) in pairs {
            inc.entry(id(&format!("o{o}")))
                .or_default()
                .insert(id(&format!("a{a}")));
        }
        let ctx = FormalContext::new(inc);
        let (exp_edges, exp_tris) = expected_dowker_simplices(&ctx);
        let rep = analyze_dowker_complex(&DowkerInput {
            context: ctx,
            max_objects: 16,
            max_simplices: 64,
        })
        .expect("dowker");
        prop_assert_eq!(rep.edge_count, exp_edges);
        prop_assert_eq!(rep.triangle_count, exp_tris);
        let simplex_euler =
            rep.vertex_count as i64 - rep.edge_count as i64 + rep.triangle_count as i64;
        let betti_euler = rep.betti_0 as i64 - rep.betti_1 as i64 + rep.betti_2 as i64;
        prop_assert_eq!(rep.euler_characteristic, simplex_euler);
        prop_assert_eq!(simplex_euler, betti_euler);
    }

    #[test]
    fn hodge_tree_has_zero_curl_and_unit_energy_sum(
        n in 2usize..=8,
        flows in prop::collection::vec(-10.0f64..=10.0, 7),
    ) {
        let cells: Vec<Id> = (0..n).map(|i| id(&format!("v{i}"))).collect();
        let edges: Vec<OrientedEdge> = (1..n)
            .map(|i| OrientedEdge {
                edge_id: id(&format!("e{i}")),
                from_idx: i - 1,
                to_idx: i,
            })
            .collect();
        let edge_flow: Vec<f64> = flows.into_iter().take(n - 1).collect();
        let total: f64 = edge_flow.iter().map(|v| v * v).sum();
        let rep = hodge_decompose_1_chains(&HodgeDecompositionInput {
            cell_ids_0: cells,
            edges_1: edges,
            faces_2: vec![],
            edge_flow,
            max_iterations: 200,
            tolerance: 1e-10,
        })
        .expect("hodge");
        prop_assert!(rep.curl_energy < 1e-12);
        if total > 1e-9 {
            let ratio_sum = rep.gradient_ratio + rep.curl_ratio + rep.harmonic_ratio;
            prop_assert!((ratio_sum - 1.0).abs() < 1e-4, "ratio_sum={ratio_sum}");
        }
    }

    #[test]
    fn mdl_summary_reconstructs_exact_subgraph(
        n in 2usize..=6,
        edges in prop::collection::vec((0usize..6, 0usize..6), 0..16),
        max_super in 1usize..=4,
    ) {
        let (store, sp) = build_mdl_store(n, &edges);
        let seeds: Vec<Id> = (0..n).map(|i| id(&format!("c{i}"))).collect();
        let expected: BTreeSet<(Id, Id)> = edges
            .into_iter()
            .filter(|&(u, v)| u != v && u < n && v < n)
            .map(|(u, v)| (id(&format!("c{u}")), id(&format!("c{v}"))))
            .collect();
        let rep = summarize_graph_mdl_in(
            &store,
            &MdlSummaryInput {
                space_id: sp,
                seed_cell_ids: seeds,
                relation_types: vec!["calls".to_owned()],
                max_cells: 16,
                max_supernodes: max_super,
                max_merges: 32,
            },
        )
        .expect("mdl");
        prop_assert!(rep.exact_reconstruction);
        prop_assert_eq!(rep.dropped_correction_loss, 0);
        prop_assert_eq!(reconstruct_mdl_edges(&rep), expected);
    }

    #[test]
    fn cochange_candidates_stay_unreviewed_with_finite_pmi(
        commits in prop::collection::vec(prop::collection::vec(0u8..6, 0..6), 0..12),
        min_count in 1usize..=3,
    ) {
        let hyperedges: Vec<CommitHyperedge> = commits
            .into_iter()
            .enumerate()
            .map(|(i, ms)| CommitHyperedge {
                commit_id: format!("c{i}"),
                member_ids: ms.into_iter().map(|m| id(&format!("f{m}"))).collect(),
            })
            .collect();
        let rep = analyze_cochange_hypergraph(&CochangeInput {
            commits: hyperedges,
            static_edges: BTreeSet::new(),
            min_cochange_count: min_count,
            max_pairs: 64,
        });
        for cand in &rep.hidden_couplings {
            prop_assert_eq!(cand.review_status, ReviewStatus::Unreviewed);
            prop_assert!(cand.pmi.is_finite());
            prop_assert!(cand.cochange_count >= min_count);
            prop_assert!(cand.left_id < cand.right_id);
        }
    }
}
