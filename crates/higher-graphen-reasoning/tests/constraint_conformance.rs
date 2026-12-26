//! Persistent conformance test runner for `higher_graphen_reasoning::constraint`.

use higher_graphen_reasoning::constraint::{
    conformance, AllenBase, AllenRelationSet, AllenSolver, DefaultAllenSolver,
    DefaultDifferenceSolver, DefaultIntervalSolver,
};

#[test]
fn diff_feasible() {
    conformance::contract_diff_feasible(&DefaultDifferenceSolver);
}

#[test]
fn diff_negative_cycle() {
    conformance::contract_diff_negative_cycle(&DefaultDifferenceSolver);
}

#[test]
fn interval_propagation_and_wipeout() {
    conformance::contract_interval_propagation_and_wipeout(&DefaultIntervalSolver);
}

#[test]
fn allen_algebra_laws() {
    conformance::contract_allen_algebra_laws(&DefaultAllenSolver);
}

#[test]
fn allen_pc2_cycle_detection() {
    conformance::contract_allen_pc2_cycle_detection(&DefaultAllenSolver);
}

#[test]
fn allen_base_composition_is_associative() {
    let solver = DefaultAllenSolver;
    for &a in &AllenBase::ALL {
        let sa = AllenRelationSet::singleton(a);
        for &b in &AllenBase::ALL {
            let sb = AllenRelationSet::singleton(b);
            let ab = solver.compose(sa, sb);
            for &c in &AllenBase::ALL {
                let sc = AllenRelationSet::singleton(c);
                let bc = solver.compose(sb, sc);
                assert_eq!(
                    solver.compose(ab, sc),
                    solver.compose(sa, bc),
                    "associativity failed for ({a:?}, {b:?}, {c:?})"
                );
            }
        }
    }
}

#[test]
fn h6_interval_disequality_excludes_interior_value() {
    use higher_graphen_core::Id;
    use higher_graphen_reasoning::constraint::{
        propagate_intervals, BoundKind, IntervalConstraint, IntervalDomain, IntervalProblem,
        OrderOp,
    };
    use std::collections::{BTreeMap, BTreeSet};
    let id = |s: &str| Id::new(s).expect("id");
    let mut domains = BTreeMap::new();
    domains.insert(
        id("x"),
        IntervalDomain {
            lo: Some((1, BoundKind::Closed)),
            hi: Some((3, BoundKind::Closed)),
            excluded: BTreeSet::new(),
        },
    );
    domains.insert(
        id("y"),
        IntervalDomain {
            lo: Some((2, BoundKind::Closed)),
            hi: Some((2, BoundKind::Closed)),
            excluded: BTreeSet::new(),
        },
    );
    let prob = IntervalProblem {
        space_id: Some(id("space/i")),
        domains,
        constraints: vec![IntervalConstraint {
            id: id("ne"),
            lhs: id("x"),
            op: OrderOp::Ne,
            rhs: id("y"),
            source: None,
        }],
    };
    let rep = propagate_intervals(&prob).expect("ok");
    assert!(rep.consistent);
    assert!(rep.domains[&id("x")].contains(1));
    assert!(!rep.domains[&id("x")].contains(2));
    assert!(rep.domains[&id("x")].contains(3));
}

#[test]
fn h7_strict_order_cycle_over_wide_domain_terminates_immediately() {
    use higher_graphen_core::Id;
    use higher_graphen_reasoning::constraint::{
        propagate_intervals, BoundKind, IntervalConstraint, IntervalDomain, IntervalProblem,
        OrderOp,
    };
    use std::collections::{BTreeMap, BTreeSet};
    let id = |s: &str| Id::new(s).expect("id");
    let mut domains = BTreeMap::new();
    let wide = IntervalDomain {
        lo: Some((0, BoundKind::Closed)),
        hi: Some((i64::MAX, BoundKind::Closed)),
        excluded: BTreeSet::new(),
    };
    domains.insert(id("x"), wide.clone());
    domains.insert(id("y"), wide);
    let prob = IntervalProblem {
        space_id: Some(id("space/i")),
        domains,
        constraints: vec![
            IntervalConstraint {
                id: id("c1"),
                lhs: id("x"),
                op: OrderOp::Lt,
                rhs: id("y"),
                source: None,
            },
            IntervalConstraint {
                id: id("c2"),
                lhs: id("y"),
                op: OrderOp::Lt,
                rhs: id("x"),
                source: None,
            },
        ],
    };
    let rep = propagate_intervals(&prob).expect("ok");
    assert!(!rep.consistent);
    assert!(!rep.obstructions.is_empty());
}

#[test]
fn m1_difference_solver_translates_potential_origin_into_i64_range() {
    use higher_graphen_core::Id;
    use higher_graphen_reasoning::constraint::{
        solve_difference_constraints, DifferenceConstraint, DifferenceSystem,
    };
    let id = |s: &str| Id::new(s).expect("id");
    let sys = DifferenceSystem {
        space_id: Some(id("space/c")),
        constraints: vec![
            DifferenceConstraint {
                id: id("c1"),
                lhs: id("x"),
                rhs: id("y"),
                upper_bound: i64::MIN,
                source: None,
            },
            DifferenceConstraint {
                id: id("c2"),
                lhs: id("y"),
                rhs: id("z"),
                upper_bound: -1,
                source: None,
            },
        ],
    };
    let rep = solve_difference_constraints(&sys).expect("feasible via translation");
    assert!(rep.satisfiable);
    let m = rep.assignment.expect("assignment");
    assert!(i128::from(m[&id("x")]) - i128::from(m[&id("y")]) <= i128::from(i64::MIN));
    assert!(i128::from(m[&id("y")]) - i128::from(m[&id("z")]) <= -1);
}

#[test]
fn r2_h1_multi_disequality_and_eq_exclusion_propagation() {
    use higher_graphen_core::Id;
    use higher_graphen_reasoning::constraint::{
        propagate_intervals, BoundKind, IntervalConstraint, IntervalDomain, IntervalProblem,
        OrderOp,
    };
    use std::collections::{BTreeMap, BTreeSet};
    let id = |s: &str| Id::new(s).expect("id");
    let dom = |lo, hi| IntervalDomain {
        lo: Some((lo, BoundKind::Closed)),
        hi: Some((hi, BoundKind::Closed)),
        excluded: BTreeSet::new(),
    };
    let c = |cid: &str, l: &str, op, r: &str| IntervalConstraint {
        id: id(cid),
        lhs: id(l),
        op,
        rhs: id(r),
        source: None,
    };
    let mut domains = BTreeMap::new();
    domains.insert(id("x"), dom(1, 3));
    domains.insert(id("y"), dom(1, 3));
    domains.insert(id("a"), dom(2, 2));
    domains.insert(id("b"), dom(1, 1));
    let prob = IntervalProblem {
        space_id: Some(id("space/i")),
        domains,
        constraints: vec![
            c("xa", "x", OrderOp::Ne, "a"),
            c("ya", "y", OrderOp::Ne, "a"),
            c("xb", "x", OrderOp::Ne, "b"),
            c("yb", "y", OrderOp::Ne, "b"),
            c("xy", "x", OrderOp::Ne, "y"),
        ],
    };
    let rep = propagate_intervals(&prob).expect("ok");
    assert!(!rep.consistent);
    assert!(!rep.wiped_out_vars.is_empty());

    let mut eq_doms = BTreeMap::new();
    eq_doms.insert(
        id("u"),
        IntervalDomain {
            lo: Some((1, BoundKind::Closed)),
            hi: Some((3, BoundKind::Closed)),
            excluded: BTreeSet::from([2]),
        },
    );
    eq_doms.insert(id("v"), dom(1, 3));
    let eq_rep = propagate_intervals(&IntervalProblem {
        space_id: Some(id("space/i")),
        domains: eq_doms,
        constraints: vec![c("uv", "u", OrderOp::Eq, "v")],
    })
    .expect("ok");
    assert!(eq_rep.consistent);
    assert!(!eq_rep.domains[&id("v")].contains(2));
}

#[test]
fn r2_m1_order_cycle_reports_only_cycle_vars_not_fake_wipeout() {
    use higher_graphen_core::Id;
    use higher_graphen_reasoning::constraint::{
        propagate_intervals, BoundKind, IntervalConstraint, IntervalDomain, IntervalProblem,
        OrderOp,
    };
    use std::collections::{BTreeMap, BTreeSet};
    let id = |s: &str| Id::new(s).expect("id");
    let dom = IntervalDomain {
        lo: Some((0, BoundKind::Closed)),
        hi: Some((100, BoundKind::Closed)),
        excluded: BTreeSet::new(),
    };
    let mut domains = BTreeMap::new();
    domains.insert(id("x"), dom.clone());
    domains.insert(id("y"), dom.clone());
    domains.insert(id("z"), dom);
    let c = |cid: &str, l: &str, op, r: &str| IntervalConstraint {
        id: id(cid),
        lhs: id(l),
        op,
        rhs: id(r),
        source: None,
    };
    let rep = propagate_intervals(&IntervalProblem {
        space_id: Some(id("space/i")),
        domains,
        constraints: vec![
            c("xy", "x", OrderOp::Lt, "y"),
            c("yx", "y", OrderOp::Lt, "x"),
            c("zx", "z", OrderOp::Le, "x"),
        ],
    })
    .expect("ok");
    assert!(!rep.consistent);
    assert!(rep.wiped_out_vars.is_empty());
    let details = rep.obstructions[0]
        .explanation
        .details
        .as_deref()
        .unwrap_or("");
    assert!(details.contains("x") && details.contains("y"));
    assert!(!details.contains("z"));
}

#[test]
fn r2_m2_one_sided_overflow_and_excluded_bounds_are_empty() {
    use higher_graphen_reasoning::constraint::{BoundKind, IntervalDomain};
    use std::collections::BTreeSet;
    let d1 = IntervalDomain {
        lo: Some((i64::MAX, BoundKind::Open)),
        hi: None,
        excluded: BTreeSet::new(),
    };
    let d2 = IntervalDomain {
        lo: None,
        hi: Some((i64::MIN, BoundKind::Open)),
        excluded: BTreeSet::new(),
    };
    let d3 = IntervalDomain {
        lo: Some((i64::MAX, BoundKind::Closed)),
        hi: None,
        excluded: BTreeSet::from([i64::MAX]),
    };
    assert!(d1.is_empty());
    assert!(d2.is_empty());
    assert!(d3.is_empty());
}

#[test]
fn r3_high1_one_sided_singleton_extremum_disequality_wipeout() {
    use higher_graphen_core::Id;
    use higher_graphen_reasoning::constraint::{
        propagate_intervals, BoundKind, IntervalConstraint, IntervalDomain, IntervalProblem,
        OrderOp,
    };
    use std::collections::{BTreeMap, BTreeSet};
    let id = |s: &str| Id::new(s).expect("id");
    let hi_single = IntervalDomain {
        lo: Some((i64::MAX - 1, BoundKind::Closed)),
        hi: None,
        excluded: BTreeSet::from([i64::MAX - 1]),
    };
    let mut hi_doms = BTreeMap::new();
    hi_doms.insert(id("x"), hi_single.clone());
    hi_doms.insert(id("y"), hi_single);
    let hi_rep = propagate_intervals(&IntervalProblem {
        space_id: Some(id("space/i")),
        domains: hi_doms,
        constraints: vec![IntervalConstraint {
            id: id("ne"),
            lhs: id("x"),
            op: OrderOp::Ne,
            rhs: id("y"),
            source: None,
        }],
    })
    .expect("ok");
    assert!(!hi_rep.consistent);
    assert!(!hi_rep.wiped_out_vars.is_empty());

    let lo_single = IntervalDomain {
        lo: None,
        hi: Some((i64::MIN + 1, BoundKind::Closed)),
        excluded: BTreeSet::from([i64::MIN + 1]),
    };
    let mut lo_doms = BTreeMap::new();
    lo_doms.insert(id("x"), lo_single.clone());
    lo_doms.insert(id("y"), lo_single);
    let lo_rep = propagate_intervals(&IntervalProblem {
        space_id: Some(id("space/i")),
        domains: lo_doms,
        constraints: vec![IntervalConstraint {
            id: id("ne"),
            lhs: id("x"),
            op: OrderOp::Ne,
            rhs: id("y"),
            source: None,
        }],
    })
    .expect("ok");
    assert!(!lo_rep.consistent);
    assert!(!lo_rep.wiped_out_vars.is_empty());
}

#[test]
fn r3_medium1_strict_self_loop_reports_order_cycle_not_ac3_wipeout() {
    use higher_graphen_core::Id;
    use higher_graphen_reasoning::constraint::{
        propagate_intervals, BoundKind, IntervalConstraint, IntervalDomain, IntervalProblem,
        OrderOp,
    };
    use std::collections::{BTreeMap, BTreeSet};
    let id = |s: &str| Id::new(s).expect("id");
    let mut domains = BTreeMap::new();
    domains.insert(
        id("x"),
        IntervalDomain {
            lo: Some((0, BoundKind::Closed)),
            hi: Some((10, BoundKind::Closed)),
            excluded: BTreeSet::new(),
        },
    );
    let rep = propagate_intervals(&IntervalProblem {
        space_id: Some(id("space/i")),
        domains,
        constraints: vec![IntervalConstraint {
            id: id("self_lt"),
            lhs: id("x"),
            op: OrderOp::Lt,
            rhs: id("x"),
            source: None,
        }],
    })
    .expect("ok");
    assert!(!rep.consistent);
    assert!(rep.wiped_out_vars.is_empty());
    assert_eq!(rep.obstructions[0].id.as_str(), "obs/interval/order-cycle");
}

#[test]
fn r4_high1_strict_order_tightens_implicit_i64_extrema() {
    use higher_graphen_core::Id;
    use higher_graphen_reasoning::constraint::{
        propagate_intervals, IntervalConstraint, IntervalDomain, IntervalProblem, OrderOp,
    };
    use std::collections::BTreeMap;
    let id = |s: &str| Id::new(s).expect("id");
    let mut domains = BTreeMap::new();
    domains.insert(id("x"), IntervalDomain::default());
    domains.insert(id("y"), IntervalDomain::default());
    let rep = propagate_intervals(&IntervalProblem {
        space_id: Some(id("space/i")),
        domains,
        constraints: vec![IntervalConstraint {
            id: id("xy"),
            lhs: id("x"),
            op: OrderOp::Lt,
            rhs: id("y"),
            source: None,
        }],
    })
    .expect("ok");
    assert!(rep.consistent);
    assert!(!rep.domains[&id("x")].contains(i64::MAX));
    assert!(!rep.domains[&id("y")].contains(i64::MIN));
}
