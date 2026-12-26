//! Volatile BoDD Phase B implementation stub for integer interval CSP (AC-3).

use super::spec::{IntervalProblem, IntervalReport, IntervalSolver};
use higher_graphen_core::Result;

/// Default deterministic AC-3 integer interval propagator.
#[derive(Clone, Copy, Debug, Default)]
pub struct DefaultIntervalSolver;

impl IntervalSolver for DefaultIntervalSolver {
    fn propagate(&self, _problem: &IntervalProblem) -> Result<IntervalReport> {
        todo!("BoDD Phase A hole: implement DefaultIntervalSolver::propagate in Phase B")
    }
}
