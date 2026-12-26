//! Implementation-independent conformance tests for `constraint`.

use super::spec::{
    AllenBase, AllenEdge, AllenNetwork, AllenRelationSet, AllenSolver, BoundKind,
    DifferenceConstraint, DifferenceSolver, DifferenceSystem, IntervalConstraint, IntervalDomain,
    IntervalProblem, IntervalSolver, OrderOp,
};
use higher_graphen_core::{Id, ReviewStatus};
use std::collections::BTreeMap;

fn id(s: &str) -> Id {
    Id::new(s).unwrap_or_else(|_| panic!("valid id {s}"))
}

fn diff(cid: &str, lhs: &str, rhs: &str, ub: i64) -> DifferenceConstraint {
    DifferenceConstraint {
        id: id(cid),
        lhs: id(lhs),
        rhs: id(rhs),
        upper_bound: ub,
        source: None,
    }
}

/// Verifies feasible difference system yields a valid integer assignment.
pub fn contract_diff_feasible<S: DifferenceSolver>(solver: &S) {
    let sys = DifferenceSystem {
        space_id: Some(id("space/c")),
        constraints: vec![
            diff("c1", "approval", "start", 7),
            diff("c2", "refund", "approval", 3),
            diff("c3", "start", "refund", -5),
        ],
    };
    let rep = solver.solve(&sys).expect("solve ok");
    assert!(rep.satisfiable);
    let model = rep.assignment.expect("assignment present");
    for c in &sys.constraints {
        let l = i128::from(model[&c.lhs]);
        let r = i128::from(model[&c.rhs]);
        assert!(l - r <= i128::from(c.upper_bound));
    }
    assert!(rep.obstructions.is_empty());
}

/// Verifies infeasible difference system returns a strictly negative cycle witness.
pub fn contract_diff_negative_cycle<S: DifferenceSolver>(solver: &S) {
    let sys = DifferenceSystem {
        space_id: Some(id("space/c")),
        constraints: vec![
            diff("c_window", "refund", "start", 7),
            diff("c_min_approve", "start", "refund", -10),
        ],
    };
    let rep = solver.solve(&sys).expect("solve ok");
    assert!(!rep.satisfiable);
    let cycle = rep.negative_cycle.expect("cycle witness");
    assert!(cycle.total_weight < 0);
    assert!(!cycle.constraint_ids.is_empty());
    assert!(!rep.obstructions.is_empty());
    assert!(rep
        .obstructions
        .iter()
        .all(|o| o.provenance.review_status == ReviewStatus::Unreviewed));
}

/// Verifies interval CSP AC-3 tightening and empty-domain wipeout detection.
pub fn contract_interval_propagation_and_wipeout<S: IntervalSolver>(solver: &S) {
    let mut domains = BTreeMap::new();
    domains.insert(
        id("x"),
        IntervalDomain {
            lo: Some((1, BoundKind::Closed)),
            hi: Some((10, BoundKind::Closed)),
            excluded: Default::default(),
        },
    );
    domains.insert(
        id("y"),
        IntervalDomain {
            lo: Some((5, BoundKind::Closed)),
            hi: Some((8, BoundKind::Closed)),
            excluded: Default::default(),
        },
    );
    let ok_prob = IntervalProblem {
        space_id: Some(id("space/i")),
        domains: domains.clone(),
        constraints: vec![IntervalConstraint {
            id: id("c1"),
            lhs: id("x"),
            op: OrderOp::Lt,
            rhs: id("y"),
            source: None,
        }],
    };
    let rep = solver.propagate(&ok_prob).expect("propagate ok");
    assert!(rep.consistent);
    assert!(
        rep.domains[&id("x")].hi <= Some((7, BoundKind::Closed))
            || rep.domains[&id("x")].hi == Some((8, BoundKind::Open))
    );

    let mut bad_domains = domains;
    bad_domains.insert(
        id("x"),
        IntervalDomain {
            lo: Some((10, BoundKind::Closed)),
            hi: Some((12, BoundKind::Closed)),
            excluded: Default::default(),
        },
    );
    let bad_prob = IntervalProblem {
        space_id: Some(id("space/i")),
        domains: bad_domains,
        constraints: vec![IntervalConstraint {
            id: id("c_bad"),
            lhs: id("x"),
            op: OrderOp::Le,
            rhs: id("y"),
            source: None,
        }],
    };
    let bad_rep = solver.propagate(&bad_prob).expect("propagate bad");
    assert!(!bad_rep.consistent);
    assert!(!bad_rep.wiped_out_vars.is_empty());
    assert!(!bad_rep.obstructions.is_empty());
}

/// Verifies algebraic laws of Allen's 13x13 composition table.
pub fn contract_allen_algebra_laws<S: AllenSolver>(solver: &S) {
    let eq = AllenRelationSet::singleton(AllenBase::Equals);
    for &a in &AllenBase::ALL {
        let sa = AllenRelationSet::singleton(a);
        assert_eq!(
            solver.compose(sa, eq),
            sa,
            "right identity failed for {a:?}"
        );
        assert_eq!(solver.compose(eq, sa), sa, "left identity failed for {a:?}");
        assert_eq!(
            solver.converse(solver.converse(sa)),
            sa,
            "converse involution failed for {a:?}"
        );
        for &b in &AllenBase::ALL {
            let sb = AllenRelationSet::singleton(b);
            let lhs = solver.converse(solver.compose(sa, sb));
            let rhs = solver.compose(solver.converse(sb), solver.converse(sa));
            assert_eq!(lhs, rhs, "anti-homomorphism failed for ({a:?}, {b:?})");
            assert!(!solver.compose(sa, sb).is_empty());
        }
    }
}

/// Verifies PC-2 detects impossible Allen cycles and preserves consistent chains.
pub fn contract_allen_pc2_cycle_detection<S: AllenSolver>(solver: &S) {
    let bad = AllenNetwork {
        space_id: Some(id("space/t")),
        intervals: vec![id("a"), id("b"), id("c")],
        edges: vec![
            AllenEdge {
                id: id("e1"),
                from: id("a"),
                to: id("b"),
                relations: AllenRelationSet::singleton(AllenBase::Before),
                source: None,
            },
            AllenEdge {
                id: id("e2"),
                from: id("b"),
                to: id("c"),
                relations: AllenRelationSet::singleton(AllenBase::Before),
                source: None,
            },
            AllenEdge {
                id: id("e3"),
                from: id("c"),
                to: id("a"),
                relations: AllenRelationSet::singleton(AllenBase::Before),
                source: None,
            },
        ],
    };
    let rep = solver.check_consistency(&bad).expect("pc2 ok");
    assert!(!rep.path_consistent);
    assert!(rep.conflict_witness.is_some());
    assert!(!rep.obstructions.is_empty());

    let good = AllenNetwork {
        space_id: Some(id("space/t")),
        intervals: vec![id("a"), id("b"), id("c")],
        edges: vec![
            AllenEdge {
                id: id("e1"),
                from: id("a"),
                to: id("b"),
                relations: AllenRelationSet::singleton(AllenBase::Before),
                source: None,
            },
            AllenEdge {
                id: id("e2"),
                from: id("b"),
                to: id("c"),
                relations: AllenRelationSet::singleton(AllenBase::Before),
                source: None,
            },
        ],
    };
    let good_rep = solver.check_consistency(&good).expect("pc2 ok");
    assert!(good_rep.path_consistent);
    assert!(good_rep.obstructions.is_empty());
    assert_eq!(
        good_rep.tightened.get(&(id("a"), id("c"))),
        Some(&AllenRelationSet::singleton(AllenBase::Before))
    );
}
