//! Dung abstract argumentation framework and priority-aware defeasible logic.
//!
//! Persistent BoDD boundary (`mod.rs`, `spec.rs`, `conformance.rs`) is separated
//! from volatile implementation modules (`impl_af.rs`, `impl_defeasible.rs`, `impl_compare.rs`).

pub mod conformance;
mod impl_af;
mod impl_compare;
mod impl_defeasible;
pub mod spec;

pub use impl_af::DefaultArgumentationSolver;
pub use impl_defeasible::DefaultDefeasibleEvaluator;
pub use spec::*;

use higher_graphen_core::Result;

/// Analyzes a Dung argumentation framework using [`DefaultArgumentationSolver`].
pub fn analyze_argumentation(
    framework: &ArgumentationFramework,
    options: &ArgumentationOptions,
) -> Result<ArgumentationReport> {
    DefaultArgumentationSolver.analyze(framework, options)
}

/// Evaluates a priority-aware defeasible theory using [`DefaultDefeasibleEvaluator`].
pub fn evaluate_defeasible_theory(
    theory: &DefeasibleTheory,
    options: &ArgumentationOptions,
) -> Result<DefeasibleReport> {
    DefaultDefeasibleEvaluator.evaluate(theory, options)
}

/// Compares two defeasible theory branches over shared facts using [`DefaultDefeasibleEvaluator`].
pub fn compare_defeasible_theories(
    input: &DefeasibleComparisonInput,
    options: &ArgumentationOptions,
) -> Result<DefeasibleComparisonReport> {
    DefaultDefeasibleEvaluator.compare(input, options)
}
