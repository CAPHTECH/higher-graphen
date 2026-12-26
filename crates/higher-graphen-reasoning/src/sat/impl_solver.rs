//! Volatile BoDD Phase B implementation stub for the deterministic propositional SAT solver.

use super::spec::{CnfFormula, SatOptions, SatReport, SatSolver};
use higher_graphen_core::Result;

/// Default deterministic DPLL/CDCL SAT solver.
#[derive(Clone, Copy, Debug, Default)]
pub struct DefaultSatSolver;

impl SatSolver for DefaultSatSolver {
    fn solve(&self, _formula: &CnfFormula, _options: &SatOptions) -> Result<SatReport> {
        todo!("BoDD Phase A hole: implement DefaultSatSolver::solve in Phase B")
    }
}
