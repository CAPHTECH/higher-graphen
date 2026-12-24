//! Multi-objective Pareto optimization, minimum hitting set, submodular knapsack,
//! and adaptive batch value-of-information planning.

mod pareto;
mod submodular;
#[cfg(test)]
mod tests;

pub use pareto::{
    solve_minimum_hitting_set, solve_pareto_optimization, HittingSetProblem, HittingSetReport,
    Objective, ObjectiveDirection, OptimizationCandidate, OptimizationProblem, OptimizationReport,
    OptimizationStatus,
};
pub use submodular::{
    plan_batch_voi, solve_submodular_knapsack, BatchVoiReport, BatchVoiStep, SubmodularCandidate,
    SubmodularProblem, SubmodularReport,
};
