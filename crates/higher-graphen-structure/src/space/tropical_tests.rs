use super::*;
use crate::space::semiring::Semiring;
use higher_graphen_core::Id;
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

fn id(s: &str) -> Id {
    Id::new(s).expect("valid id")
}

fn edge(eid: &str, from: &str, to: &str, weight: i64) -> WeightedDirectedEdge {
    WeightedDirectedEdge::new(id(eid), id(from), id(to), weight)
}

fn make_graph(nodes: &[&str], edges: Vec<WeightedDirectedEdge>) -> DirectedWeightedGraph {
    DirectedWeightedGraph::new(nodes.iter().map(|s| id(s)), edges)
}

/// Exact brute-force enumeration of all simple directed cycles for small graphs.
fn brute_force_max_cycle_mean(graph: &DirectedWeightedGraph) -> Option<RationalMean> {
    let mut adj: BTreeMap<&Id, Vec<(&Id, i64)>> = BTreeMap::new();
    for n in &graph.node_ids {
        adj.entry(n).or_default();
    }
    for e in &graph.edges {
        adj.entry(&e.from).or_default().push((&e.to, e.weight));
    }
    let mut best: Option<RationalMean> = None;
    for start in &graph.node_ids {
        let mut visited = BTreeSet::from([start]);
        dfs_simple_cycles(start, start, 0, 0, &adj, &mut visited, &mut best);
    }
    best
}

fn dfs_simple_cycles<'a>(
    start: &'a Id,
    curr: &'a Id,
    sum: i128,
    len: u64,
    adj: &BTreeMap<&'a Id, Vec<(&'a Id, i64)>>,
    visited: &mut BTreeSet<&'a Id>,
    best: &mut Option<RationalMean>,
) {
    let Some(nexts) = adj.get(curr) else {
        return;
    };
    for &(to, w) in nexts {
        let new_sum = sum + i128::from(w);
        let new_len = len + 1;
        if to == start {
            let ratio = RationalMean::new(new_sum, new_len).expect("positive len");
            if best.is_none_or(|b| ratio > b) {
                *best = Some(ratio);
            }
        } else if to > start && visited.insert(to) {
            dfs_simple_cycles(start, to, new_sum, new_len, adj, visited, best);
            visited.remove(to);
        }
    }
}

fn assert_karp_matches_oracle(graph: &DirectedWeightedGraph) {
    let expected = brute_force_max_cycle_mean(graph);
    let report = karp_max_cycle_mean(graph).expect("karp succeeds");
    assert_eq!(report.lambda_max, expected);
    assert_eq!(report.has_cycle, expected.is_some());
    if let Some(expected_mean) = expected {
        let witness = report.bottleneck_cycle.as_ref().expect("witness cycle");
        assert_eq!(witness.mean, expected_mean);
        assert_eq!(witness.node_ids.len() as u64, witness.edge_count);
        assert_eq!(witness.edge_ids.len() as u64, witness.edge_count);
        verify_witness_edges(graph, witness);
    } else {
        assert!(report.bottleneck_cycle.is_none());
    }
}

fn verify_witness_edges(graph: &DirectedWeightedGraph, witness: &CycleWitness) {
    let edge_map: BTreeMap<&Id, &WeightedDirectedEdge> =
        graph.edges.iter().map(|e| (&e.id, e)).collect();
    let mut sum = 0i128;
    let k = witness.node_ids.len();
    for i in 0..k {
        let e = edge_map[&witness.edge_ids[i]];
        assert_eq!(e.from, witness.node_ids[i]);
        assert_eq!(e.to, witness.node_ids[(i + 1) % k]);
        sum += i128::from(e.weight);
    }
    assert_eq!(sum, witness.total_weight);
    assert_eq!(RationalMean::new(sum, k as u64).unwrap(), witness.mean);
}

#[test]
fn max_plus_weight_satisfies_semiring_axioms() {
    let samples = [
        MaxPlusWeight::zero(),
        MaxPlusWeight::one(),
        MaxPlusWeight::finite(-7),
        MaxPlusWeight::finite(-1),
        MaxPlusWeight::finite(0),
        MaxPlusWeight::finite(4),
        MaxPlusWeight::finite(13),
    ];
    for &a in &samples {
        assert_eq!(a.add(&MaxPlusWeight::zero()), a);
        assert_eq!(MaxPlusWeight::zero().add(&a), a);
        assert_eq!(a.mul(&MaxPlusWeight::one()), a);
        assert_eq!(MaxPlusWeight::one().mul(&a), a);
        assert_eq!(a.mul(&MaxPlusWeight::zero()), MaxPlusWeight::zero());
        assert_eq!(MaxPlusWeight::zero().mul(&a), MaxPlusWeight::zero());
        assert_eq!(a.add(&a), a);
        check_binary_axioms(a, &samples);
    }
}

fn check_binary_axioms(a: MaxPlusWeight, samples: &[MaxPlusWeight]) {
    for &b in samples {
        assert_eq!(a.add(&b), b.add(&a));
        assert_eq!(a.mul(&b), b.mul(&a));
        for &c in samples {
            assert_eq!(a.add(&b).add(&c), a.add(&b.add(&c)));
            assert_eq!(a.mul(&b).mul(&c), a.mul(&b.mul(&c)));
            assert_eq!(a.mul(&b.add(&c)), a.mul(&b).add(&a.mul(&c)));
            assert_eq!(a.add(&b).mul(&c), a.mul(&c).add(&b.mul(&c)));
        }
    }
}

#[test]
fn karp_matches_brute_force_on_mixed_and_negative_graphs() {
    let g1 = make_graph(
        &["a", "b", "c", "d"],
        vec![
            edge("e1", "a", "b", 3),
            edge("e2", "b", "c", 2),
            edge("e3", "c", "a", -1),
            edge("e4", "b", "d", 10),
            edge("e5", "d", "b", -4),
        ],
    );
    assert_karp_matches_oracle(&g1);
    let r1 = karp_max_cycle_mean(&g1).unwrap();
    assert_eq!(r1.lambda_max, Some(RationalMean::new(3, 1).unwrap()));

    let all_neg = make_graph(
        &["x", "y", "z"],
        vec![
            edge("n1", "x", "y", -5),
            edge("n2", "y", "z", -2),
            edge("n3", "z", "x", -4),
            edge("n4", "y", "x", -1),
        ],
    );
    assert_karp_matches_oracle(&all_neg);
    let r2 = karp_max_cycle_mean(&all_neg).unwrap();
    assert_eq!(r2.lambda_max, Some(RationalMean::new(-3, 1).unwrap()));

    let fractional = make_graph(
        &["a", "b", "c"],
        vec![
            edge("f1", "a", "b", 2),
            edge("f2", "b", "c", 3),
            edge("f3", "c", "a", 2),
            edge("f4", "a", "c", 1),
        ],
    );
    assert_karp_matches_oracle(&fractional);
    let r3 = karp_max_cycle_mean(&fractional).unwrap();
    assert_eq!(r3.lambda_max, Some(RationalMean::new(7, 3).unwrap()));
}

#[test]
fn karp_handles_self_loops_disconnected_parallel_and_acyclic() {
    let self_loop = make_graph(
        &["a", "b"],
        vec![
            edge("s1", "a", "a", -2),
            edge("s2", "a", "b", 100),
            edge("s3", "b", "b", -1),
        ],
    );
    assert_karp_matches_oracle(&self_loop);
    let rep = karp_max_cycle_mean(&self_loop).unwrap();
    assert_eq!(rep.lambda_max, Some(RationalMean::new(-1, 1).unwrap()));
    assert_eq!(rep.component_results.len(), 2);
    assert!(rep.acyclic_node_ids.is_empty());

    let disconnected = make_graph(
        &["c1", "c2", "d1", "d2", "d3", "iso"],
        vec![
            edge("p1", "c1", "c2", 1),
            edge("p2", "c2", "c1", 2),
            edge("q1", "d1", "d2", 5),
            edge("q2", "d2", "d3", 1),
            edge("q3", "d3", "d1", 0),
            edge("bridge", "iso", "c1", 99),
        ],
    );
    assert_karp_matches_oracle(&disconnected);
    let drep = karp_max_cycle_mean(&disconnected).unwrap();
    assert_eq!(drep.lambda_max, Some(RationalMean::new(2, 1).unwrap()));
    assert_eq!(drep.acyclic_node_ids, BTreeSet::from([id("iso")]));

    let parallel = make_graph(
        &["u", "v"],
        vec![
            edge("m1", "u", "v", 1),
            edge("m2", "u", "v", 7),
            edge("m3", "v", "u", 0),
        ],
    );
    assert_karp_matches_oracle(&parallel);
    assert_eq!(
        karp_max_cycle_mean(&parallel).unwrap().lambda_max,
        Some(RationalMean::new(7, 2).unwrap())
    );

    let dag = make_graph(
        &["a", "b", "c"],
        vec![edge("e1", "a", "b", 4), edge("e2", "b", "c", 5)],
    );
    assert_karp_matches_oracle(&dag);
    assert_eq!(karp_max_cycle_mean(&dag).unwrap().acyclic_node_ids.len(), 3);

    let empty = make_graph(&[], vec![]);
    assert_karp_matches_oracle(&empty);
}

#[test]
fn dag_critical_path_identifies_zero_float_and_sole_bottlenecks() {
    let g = make_graph(
        &["s", "a", "b", "m", "t"],
        vec![
            edge("sa", "s", "a", 4),
            edge("sb", "s", "b", 2),
            edge("am", "a", "m", 3),
            edge("bm", "b", "m", 3),
            edge("mt", "m", "t", 5),
        ],
    );
    let report = solve_dag_critical_path(&g).unwrap();
    assert_eq!(report.makespan, 12);
    assert_eq!(
        report.critical_edge_ids,
        BTreeSet::from([id("sa"), id("am"), id("mt")])
    );
    assert_eq!(
        report.critical_node_ids,
        BTreeSet::from([id("s"), id("a"), id("m"), id("t")])
    );
    assert_eq!(report.edge_schedules[&id("sb")].total_float, 2);
    assert_eq!(report.edge_schedules[&id("bm")].total_float, 2);
    assert_eq!(report.edge_schedules[&id("bm")].free_float, 2);
    assert!(report.sensitivity[&id("sa")].is_sole_bottleneck);
    assert_eq!(
        report.sensitivity[&id("sa")].decrease_by_one_makespan_delta,
        -1
    );
    assert!(!report.sensitivity[&id("sb")].is_sole_bottleneck);
    assert_eq!(
        report.sensitivity[&id("sb")].max_delay_without_makespan_increase,
        2
    );
}

#[test]
fn dag_sensitivity_handles_parallel_critical_paths_and_negative_weights() {
    let g = make_graph(
        &["s", "a", "b", "m", "t"],
        vec![
            edge("sa", "s", "a", 3),
            edge("am", "a", "m", 4),
            edge("sb", "s", "b", 5),
            edge("bm", "b", "m", 2),
            edge("mt", "m", "t", 6),
        ],
    );
    let report = solve_dag_critical_path(&g).unwrap();
    assert_eq!(report.makespan, 13);
    assert_eq!(report.critical_edge_ids.len(), 5);
    assert!(!report.sensitivity[&id("sa")].is_sole_bottleneck);
    assert_eq!(
        report.sensitivity[&id("sa")].decrease_by_one_makespan_delta,
        0
    );
    assert!(report.sensitivity[&id("mt")].is_sole_bottleneck);
    assert_eq!(
        report.sensitivity[&id("mt")].decrease_by_one_makespan_delta,
        -1
    );
    verify_sensitivity_by_perturbation(&g, &report);

    let neg = make_graph(
        &["s", "x", "t"],
        vec![edge("sx", "s", "x", 10), edge("xt", "x", "t", -5)],
    );
    let neg_rep = solve_dag_critical_path(&neg).unwrap();
    assert_eq!(neg_rep.makespan, 10);
    assert!(!neg_rep.sensitivity[&id("xt")].is_sole_bottleneck);
    verify_sensitivity_by_perturbation(&neg, &neg_rep);
}

fn verify_sensitivity_by_perturbation(g: &DirectedWeightedGraph, report: &DagCriticalPathReport) {
    for e in &g.edges {
        let mut inc = g.clone();
        inc.edges.iter_mut().find(|x| x.id == e.id).unwrap().weight += 1;
        let inc_delta = solve_dag_critical_path(&inc).unwrap().makespan - report.makespan;
        let sens = &report.sensitivity[&e.id];
        assert_eq!(inc_delta, sens.increase_impact_per_unit);

        let mut dec = g.clone();
        dec.edges.iter_mut().find(|x| x.id == e.id).unwrap().weight -= 1;
        let dec_delta = solve_dag_critical_path(&dec).unwrap().makespan - report.makespan;
        assert_eq!(dec_delta, sens.decrease_by_one_makespan_delta);
    }
}

#[test]
fn dag_rejects_cycles_and_invalid_graphs() {
    let cyclic = make_graph(
        &["a", "b", "c"],
        vec![
            edge("e1", "a", "b", 1),
            edge("e2", "b", "c", 2),
            edge("e3", "c", "a", 3),
        ],
    );
    let err = solve_dag_critical_path(&cyclic).expect_err("cycle rejected");
    assert_eq!(err.code(), "malformed_field");

    let self_loop = make_graph(&["a"], vec![edge("sl", "a", "a", 0)]);
    assert_eq!(
        solve_dag_critical_path(&self_loop).unwrap_err().code(),
        "malformed_field"
    );

    let dup_node = make_graph(&["a", "a"], vec![]);
    assert_eq!(
        karp_max_cycle_mean(&dup_node).unwrap_err().code(),
        "malformed_field"
    );

    let missing_end = make_graph(&["a"], vec![edge("e1", "a", "ghost", 1)]);
    assert_eq!(
        karp_max_cycle_mean(&missing_end).unwrap_err().code(),
        "malformed_field"
    );
}

#[test]
fn tropical_reports_roundtrip_serde_and_deny_unknown_fields() {
    let g = make_graph(
        &["a", "b", "c"],
        vec![
            edge("e1", "a", "b", 3),
            edge("e2", "b", "c", 1),
            edge("e3", "c", "a", 2),
        ],
    );
    let karp = karp_max_cycle_mean(&g).unwrap();
    let json = serde_json::to_string(&karp).unwrap();
    let decoded: KarpMaxCycleMeanReport = serde_json::from_str(&json).unwrap();
    assert_eq!(decoded, karp);

    let dag = make_graph(&["a", "b"], vec![edge("e1", "a", "b", 5)]);
    let cpm = solve_dag_critical_path(&dag).unwrap();
    let cpm_json = serde_json::to_string(&cpm).unwrap();
    let cpm_decoded: DagCriticalPathReport = serde_json::from_str(&cpm_json).unwrap();
    assert_eq!(cpm_decoded, cpm);

    let bad = r#"{"lambda_max":null,"has_cycle":false,"unexpected":true}"#;
    assert!(serde_json::from_str::<KarpMaxCycleMeanReport>(bad).is_err());

    let mw = MaxPlusWeight::finite(-42);
    let mw_json = serde_json::to_string(&mw).unwrap();
    assert_eq!(serde_json::from_str::<MaxPlusWeight>(&mw_json).unwrap(), mw);
}

#[test]
fn rational_mean_overflow_safe_cmp_and_zero_weight_dag_sensitivity() {
    let big = i128::MAX / 2;
    let r_a = RationalMean::new(big, u64::MAX).unwrap();
    let r_b = RationalMean::new(big - 1, u64::MAX).unwrap();
    assert_eq!(r_a.cmp(&r_b), Ordering::Greater);
    assert_eq!(r_b.cmp(&r_a), Ordering::Less);
    assert_eq!(r_a.cmp(&r_a), Ordering::Equal);
    let neg_a = RationalMean::new(-big, u64::MAX).unwrap();
    let neg_b = RationalMean::new(-(big - 1), u64::MAX).unwrap();
    assert_eq!(neg_a.cmp(&neg_b), Ordering::Less);
    assert_eq!(
        RationalMean::new(2, 3)
            .unwrap()
            .cmp(&RationalMean::new(3, 4).unwrap()),
        Ordering::Less
    );
    assert!(RationalMean::new(1, 0).is_err());

    let zero_lead = make_graph(
        &["s", "a", "t"],
        vec![edge("sa", "s", "a", 0), edge("at", "a", "t", 5)],
    );
    let zl_rep = solve_dag_critical_path(&zero_lead).unwrap();
    assert!(zl_rep.sensitivity[&id("sa")].is_sole_bottleneck);
    verify_sensitivity_by_perturbation(&zero_lead, &zl_rep);

    let zero_tail = make_graph(
        &["s", "a", "t"],
        vec![edge("sa", "s", "a", 5), edge("at", "a", "t", 0)],
    );
    let zt_rep = solve_dag_critical_path(&zero_tail).unwrap();
    assert!(!zt_rep.sensitivity[&id("at")].is_sole_bottleneck);
    verify_sensitivity_by_perturbation(&zero_tail, &zt_rep);
}

#[test]
fn max_plus_checked_mul_enforces_exactness_at_signed_boundaries() {
    let max = MaxPlusWeight::finite(i64::MAX);
    let min = MaxPlusWeight::finite(i64::MIN);
    let one = MaxPlusWeight::finite(1);
    let neg_one = MaxPlusWeight::finite(-1);
    let zero = MaxPlusWeight::zero();

    // Exact checked_mul catches overflow rather than saturating.
    assert_eq!(max.checked_mul(one).unwrap_err().code(), "malformed_field");
    assert_eq!(
        min.checked_mul(neg_one).unwrap_err().code(),
        "malformed_field"
    );
    assert_eq!(
        max.checked_mul(neg_one).unwrap(),
        MaxPlusWeight::finite(i64::MAX - 1)
    );
    assert_eq!(
        min.checked_mul(one).unwrap(),
        MaxPlusWeight::finite(i64::MIN + 1)
    );
    assert_eq!(max.checked_mul(min).unwrap(), MaxPlusWeight::finite(-1));
    assert_eq!(max.checked_mul(zero).unwrap(), zero);
    assert_eq!(zero.checked_mul(min).unwrap(), zero);

    // Documented associativity holds whenever intermediates fit in i64.
    let lhs_exact = max.checked_mul(neg_one).unwrap().checked_mul(one).unwrap();
    let rhs_exact = max.checked_mul(neg_one.checked_mul(one).unwrap()).unwrap();
    assert_eq!(lhs_exact, rhs_exact);

    // Infallible Semiring::mul saturates at i64::MAX (documented boundedness).
    assert_ne!(max.mul(&one).mul(&neg_one), max.mul(&one.mul(&neg_one)));
}

#[test]
fn rational_mean_deserialize_canonicalizes_and_rejects_invalid_inputs() {
    let half: RationalMean = serde_json::from_str(r#"{"numerator":2,"denominator":4}"#).unwrap();
    let canonical = RationalMean::new(1, 2).unwrap();
    assert_eq!(half, canonical);
    assert_eq!(half.cmp(&canonical), Ordering::Equal);
    assert_eq!(half.numerator(), 1);
    assert_eq!(half.denominator(), 2);

    let neg: RationalMean = serde_json::from_str(r#"{"numerator":-6,"denominator":9}"#).unwrap();
    let neg_canon = RationalMean::new(-2, 3).unwrap();
    assert_eq!(neg, neg_canon);
    assert_eq!(neg.cmp(&neg_canon), Ordering::Equal);

    assert!(serde_json::from_str::<RationalMean>(r#"{"numerator":1,"denominator":0}"#).is_err());
    assert!(
        serde_json::from_str::<RationalMean>(r#"{"numerator":1,"denominator":2,"extra":1}"#)
            .is_err()
    );
}
