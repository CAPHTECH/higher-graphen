//! Exact difference constraints, numeric interval CSP (AC-3), and Allen's 13-relation
//! interval algebra (PC-2).
//!
//! Persistent BoDD boundary (`mod.rs`, `spec.rs`, `conformance.rs`) is separated
//! from volatile implementation modules (`impl_diff.rs`, `impl_interval.rs`, `impl_allen.rs`).

pub mod conformance;
mod impl_allen;
mod impl_diff;
mod impl_interval;
pub mod spec;

pub use impl_allen::DefaultAllenSolver;
pub use impl_diff::DefaultDifferenceSolver;
pub use impl_interval::DefaultIntervalSolver;
pub use spec::*;

use higher_graphen_core::Result;

/// Solves an exact `i64` difference-constraint system using [`DefaultDifferenceSolver`].
pub fn solve_difference_constraints(system: &DifferenceSystem) -> Result<DifferenceReport> {
    DefaultDifferenceSolver.solve(system)
}

/// Propagates exact `i64` interval domains using [`DefaultIntervalSolver`] (AC-3).
pub fn propagate_intervals(problem: &IntervalProblem) -> Result<IntervalReport> {
    DefaultIntervalSolver.propagate(problem)
}

/// Checks path consistency (PC-2) of an Allen interval algebra network using [`DefaultAllenSolver`].
pub fn check_allen_network(network: &AllenNetwork) -> Result<AllenReport> {
    DefaultAllenSolver.check_consistency(network)
}
