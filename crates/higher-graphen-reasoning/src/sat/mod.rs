//! Deterministic propositional SAT solver with exact MUS and bounded MCS extraction.
//!
//! Persistent BoDD boundary (`mod.rs`, `spec.rs`, `conformance.rs`) is separated
//! from volatile implementation modules (`impl_solver.rs`, `impl_mus_mcs.rs`).

pub mod conformance;
mod impl_mus_mcs;
mod impl_solver;
pub mod spec;

pub use impl_mus_mcs::DefaultMusMcsExtractor;
pub use impl_solver::DefaultSatSolver;
pub use spec::*;

use higher_graphen_core::Result;

/// Solves a CNF formula using [`DefaultSatSolver`].
pub fn solve_cnf(formula: &CnfFormula, options: &SatOptions) -> Result<SatReport> {
    DefaultSatSolver.solve(formula, options)
}

/// Extracts an irreducible minimal unsatisfiable subset (MUS) using [`DefaultMusMcsExtractor`].
pub fn extract_mus(formula: &CnfFormula, options: &SatOptions) -> Result<Option<MusReport>> {
    DefaultMusMcsExtractor.extract_mus(formula, options)
}

/// Enumerates bounded minimal correction subsets (MCS) using [`DefaultMusMcsExtractor`].
pub fn enumerate_mcs(formula: &CnfFormula, options: &SatOptions) -> Result<McsReport> {
    DefaultMusMcsExtractor.enumerate_mcs(formula, options)
}
