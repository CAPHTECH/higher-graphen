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

#[test]
fn h1_mus_returns_none_when_deletion_trial_is_inconclusive() {
    let clauses = vec![
        ("c0", vec![SatLiteral::pos(Id::new("a").expect("id"))]),
        (
            "c1",
            vec![
                SatLiteral::pos(Id::new("a").expect("id")),
                SatLiteral::pos(Id::new("b").expect("id")),
            ],
        ),
        (
            "c2",
            vec![
                SatLiteral::neg(Id::new("a").expect("id")),
                SatLiteral::neg(Id::new("b").expect("id")),
            ],
        ),
        (
            "c3",
            vec![
                SatLiteral::pos(Id::new("x").expect("id")),
                SatLiteral::pos(Id::new("y").expect("id")),
            ],
        ),
        (
            "c4",
            vec![
                SatLiteral::pos(Id::new("x").expect("id")),
                SatLiteral::neg(Id::new("y").expect("id")),
            ],
        ),
        (
            "c5",
            vec![
                SatLiteral::neg(Id::new("x").expect("id")),
                SatLiteral::pos(Id::new("y").expect("id")),
            ],
        ),
        (
            "c6",
            vec![
                SatLiteral::neg(Id::new("x").expect("id")),
                SatLiteral::neg(Id::new("y").expect("id")),
            ],
        ),
    ]
    .into_iter()
    .map(|(cid, literals)| CnfClause {
        id: Id::new(cid).expect("id"),
        literals,
        hard: false,
        source: None,
    })
    .collect();
    let formula = CnfFormula {
        space_id: Some(Id::new("space/sat").expect("id")),
        clauses,
    };
    let opts = SatOptions {
        max_conflicts: 2,
        max_mcs: 16,
    };
    let mus = higher_graphen_reasoning::sat::extract_mus(&formula, &opts).expect("ok");
    assert!(mus.is_none(), "must not return non-minimal core on Unknown");
}

#[test]
fn m5_sat_verdict_denies_unknown_fields() {
    let raw = r#"{"unknown":{"reason":"budget","extra":1}}"#;
    let parsed: Result<SatVerdict, _> = serde_json::from_str(raw);
    assert!(parsed.is_err());
}
