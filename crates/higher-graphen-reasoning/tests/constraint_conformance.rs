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
