//! Volatile BoDD Phase B implementation stub for exact difference constraints.

use super::spec::{DifferenceReport, DifferenceSolver, DifferenceSystem};
use higher_graphen_core::Result;

/// Default exact `i64` Bellman-Ford difference-constraint solver.
#[derive(Clone, Copy, Debug, Default)]
pub struct DefaultDifferenceSolver;

impl DifferenceSolver for DefaultDifferenceSolver {
    fn solve(&self, _system: &DifferenceSystem) -> Result<DifferenceReport> {
        todo!("BoDD Phase A hole: implement DefaultDifferenceSolver::solve in Phase B")
    }
}
