//! Cellular sheaf cohomology (`H^0`, `H^1`) over `F_2` and real-valued sheaf Laplacian energy.

mod diffusion;
#[cfg(test)]
mod diffusion_tests;
mod diffusion_types;
mod solver;
#[cfg(test)]
mod tests;
mod typed;
#[cfg(test)]
mod typed_tests;

pub use diffusion::{
    assemble_sheaf_laplacian, evaluate_real_sheaf_energy, solve_sheaf_diffusion,
    EdgeDisagreementWitness, RealCellularSheaf, RealEdgeRestriction, RealMatrix,
    RealSheafEnergyReport, SheafDiffusionConfig, SheafDiffusionInput, SheafDiffusionReport,
    SheafLaplacian, SheafSolveStatus, SheafSolverKind,
};
pub use solver::{
    analyze_sheaf_cohomology, evaluate_sheaf_laplacian_energy, CellularSheaf, EdgeRestriction,
    SheafCohomologyReport, SheafEnergyReport,
};
pub use typed::{
    analyze_typed_effect_sheaf, EffectLayerSheafInput, TypedCallEdge, TypedNodeStalk,
    TypedSheafReport, TypedSheafViolation, TypedSheafViolationKind, EFFECT_DB, EFFECT_IO,
    EFFECT_PANIC, EFFECT_UNSAFE,
};
