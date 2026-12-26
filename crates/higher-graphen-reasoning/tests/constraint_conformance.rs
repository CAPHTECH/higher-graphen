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
