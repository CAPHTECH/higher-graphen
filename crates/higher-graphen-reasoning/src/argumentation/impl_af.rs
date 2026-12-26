//! Volatile BoDD Phase B implementation stub for Dung abstract argumentation.

use super::spec::{
    ArgumentationFramework, ArgumentationOptions, ArgumentationReport, ArgumentationSolver,
};
use higher_graphen_core::Result;

/// Default deterministic Dung argumentation solver.
#[derive(Clone, Copy, Debug, Default)]
pub struct DefaultArgumentationSolver;

impl ArgumentationSolver for DefaultArgumentationSolver {
    fn analyze(
        &self,
        _framework: &ArgumentationFramework,
        _options: &ArgumentationOptions,
    ) -> Result<ArgumentationReport> {
        todo!("BoDD Phase A hole: implement DefaultArgumentationSolver::analyze in Phase B")
    }
}
