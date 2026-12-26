//! Persistent conformance test runner for `higher_graphen_reasoning::sat`.

use higher_graphen_core::Id;
use higher_graphen_reasoning::sat::{
    conformance, CnfClause, CnfFormula, DefaultMusMcsExtractor, DefaultSatSolver, SatLiteral,
    SatOptions, SatSolver, SatVerdict,
};
use proptest::prelude::*;

#[test]
fn empty_and_empty_clause() {
    conformance::contract_empty_and_empty_clause(&DefaultSatSolver);
}

#[test]
fn tautology_and_duplicate_id() {
    conformance::contract_tautology_and_duplicate_id(&DefaultSatSolver);
}

#[test]
fn mus_minimality() {
    conformance::contract_mus_minimality(&DefaultSatSolver, &DefaultMusMcsExtractor);
}

#[test]
fn mcs_minimality_and_hard_clauses() {
    conformance::contract_mcs_minimality_and_hard_clauses(
        &DefaultSatSolver,
        &DefaultMusMcsExtractor,
    );
}

proptest! {
    #[test]
    fn random_small_cnf_matches_truth_table_oracle(
        n_vars in 1usize..=5,
        raw_clauses in prop::collection::vec(
            prop::collection::vec((0usize..5, any::<bool>()), 1..=3),
            0..12
        ),
    ) {
        let vars: Vec<Id> = (0..n_vars).map(|i| Id::new(format!("v{i}")).expect("id")).collect();
        let clauses: Vec<CnfClause> = raw_clauses
            .into_iter()
            .enumerate()
            .map(|(idx, lits)| CnfClause {
                id: Id::new(format!("c{idx}")).expect("id"),
                literals: lits
                    .into_iter()
                    .map(|(v, neg)| SatLiteral { variable: vars[v % n_vars].clone(), negated: neg })
                    .collect(),
                hard: false,
                source: None,
            })
            .collect();
        let formula = CnfFormula { space_id: None, clauses };
        let rep = DefaultSatSolver.solve(&formula, &SatOptions::default()).expect("solve");
        let expected = conformance::brute_force_sat(&formula);
        match rep.verdict {
            SatVerdict::Sat(model) => {
                prop_assert!(expected);
                prop_assert!(conformance::satisfies(&formula, &model));
            }
            SatVerdict::Unsat => prop_assert!(!expected),
            SatVerdict::Unknown { .. } => prop_assert!(false, "small formula must terminate"),
        }
    }
}
