//! Implementation-independent conformance tests for `sat`.

use super::spec::{
    CnfClause, CnfFormula, MusMcsExtractor, SatLiteral, SatOptions, SatSolver, SatVerdict,
};
use higher_graphen_core::{Id, ReviewStatus};
use std::collections::{BTreeMap, BTreeSet};

fn id(s: &str) -> Id {
    Id::new(s).unwrap_or_else(|_| panic!("valid id {s}"))
}

fn clause(cid: &str, lits: Vec<SatLiteral>, hard: bool) -> CnfClause {
    CnfClause {
        id: id(cid),
        literals: lits,
        hard,
        source: None,
    }
}

/// Checks whether a complete boolean assignment satisfies every clause in `formula`.
pub fn satisfies(formula: &CnfFormula, model: &BTreeMap<Id, bool>) -> bool {
    formula
        .clauses
        .iter()
        .all(|c| c.literals.iter().any(|lit| lit.eval(model) == Some(true)))
}

/// Brute-force truth-table satisfiability oracle for small formulas (`<= 12` variables).
pub fn brute_force_sat(formula: &CnfFormula) -> bool {
    let vars: Vec<Id> = formula
        .clauses
        .iter()
        .flat_map(|c| c.literals.iter().map(|l| l.variable.clone()))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let n = vars.len();
    for mask in 0..(1usize << n) {
        let model: BTreeMap<Id, bool> = vars
            .iter()
            .enumerate()
            .map(|(i, v)| (v.clone(), (mask & (1usize << i)) != 0))
            .collect();
        if satisfies(formula, &model) {
            return true;
        }
    }
    false
}

/// Verifies empty formula is SAT and empty clause is immediately UNSAT.
pub fn contract_empty_and_empty_clause<S: SatSolver>(solver: &S) {
    let empty = CnfFormula::default();
    let rep = solver
        .solve(&empty, &SatOptions::default())
        .expect("empty valid");
    assert!(matches!(rep.verdict, SatVerdict::Sat(_)));

    let unsat = CnfFormula {
        space_id: Some(id("space/sat")),
        clauses: vec![clause("c0", vec![], false)],
    };
    let rep2 = solver
        .solve(&unsat, &SatOptions::default())
        .expect("empty clause valid");
    assert_eq!(rep2.verdict, SatVerdict::Unsat);
}

/// Verifies tautological clause handling and duplicate clause ID rejection.
pub fn contract_tautology_and_duplicate_id<S: SatSolver>(solver: &S) {
    let taut = CnfFormula {
        space_id: None,
        clauses: vec![clause(
            "t1",
            vec![SatLiteral::pos(id("x")), SatLiteral::neg(id("x"))],
            false,
        )],
    };
    let rep = solver.solve(&taut, &SatOptions::default()).expect("valid");
    if let SatVerdict::Sat(model) = rep.verdict {
        assert!(satisfies(&taut, &model));
    } else {
        panic!("tautology must be SAT");
    }

    let dup = CnfFormula {
        space_id: None,
        clauses: vec![
            clause("dup", vec![SatLiteral::pos(id("x"))], false),
            clause("dup", vec![SatLiteral::neg(id("x"))], false),
        ],
    };
    assert!(solver.solve(&dup, &SatOptions::default()).is_err());
}

/// Verifies MUS is irreducible and drops irrelevant satisfiable clauses.
pub fn contract_mus_minimality<S: SatSolver, M: MusMcsExtractor>(solver: &S, extractor: &M) {
    let formula = CnfFormula {
        space_id: Some(id("space/sat")),
        clauses: vec![
            clause("c_a", vec![SatLiteral::pos(id("a"))], false),
            clause(
                "c_ab",
                vec![SatLiteral::neg(id("a")), SatLiteral::pos(id("b"))],
                false,
            ),
            clause("c_nb", vec![SatLiteral::neg(id("b"))], false),
            clause("c_irrel", vec![SatLiteral::pos(id("z"))], false),
        ],
    };
    let mus = extractor
        .extract_mus(&formula, &SatOptions::default())
        .expect("mus ok")
        .expect("unsat must yield mus");
    assert_eq!(
        mus.clause_ids,
        BTreeSet::from([id("c_a"), id("c_ab"), id("c_nb")])
    );
    assert_eq!(
        mus.obstruction.provenance.review_status,
        ReviewStatus::Unreviewed
    );

    for drop_id in &mus.clause_ids {
        let reduced = CnfFormula {
            space_id: None,
            clauses: formula
                .clauses
                .iter()
                .filter(|c| mus.clause_ids.contains(&c.id) && &c.id != drop_id)
                .cloned()
                .collect(),
        };
        let rep = solver
            .solve(&reduced, &SatOptions::default())
            .expect("solve reduced");
        assert!(matches!(rep.verdict, SatVerdict::Sat(_)));
    }
}

/// Verifies MCS minimality, hard-clause protection, and `ReviewStatus::Unreviewed`.
pub fn contract_mcs_minimality_and_hard_clauses<S: SatSolver, M: MusMcsExtractor>(
    solver: &S,
    extractor: &M,
) {
    let formula = CnfFormula {
        space_id: Some(id("space/sat")),
        clauses: vec![
            clause("h_a", vec![SatLiteral::pos(id("a"))], true),
            clause("s_na", vec![SatLiteral::neg(id("a"))], false),
            clause("s_b", vec![SatLiteral::pos(id("b"))], false),
        ],
    };
    let report = extractor
        .enumerate_mcs(&formula, &SatOptions::default())
        .expect("mcs ok");
    assert!(!report.satisfiable);
    assert!(report.hard_obstruction.is_none());
    assert_eq!(report.candidates.len(), 1);
    let cand = &report.candidates[0];
    assert_eq!(cand.relax_clause_ids, BTreeSet::from([id("s_na")]));
    assert_eq!(cand.review_status, ReviewStatus::Unreviewed);

    let relaxed = CnfFormula {
        space_id: None,
        clauses: formula
            .clauses
            .iter()
            .filter(|c| !cand.relax_clause_ids.contains(&c.id))
            .cloned()
            .collect(),
    };
    let rep = solver
        .solve(&relaxed, &SatOptions::default())
        .expect("solve relaxed");
    assert!(matches!(rep.verdict, SatVerdict::Sat(_)));
}
