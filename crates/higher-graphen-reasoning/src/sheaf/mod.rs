//! Cellular sheaf cohomology (`H^0`, `H^1`) over `F_2` and real-valued sheaf Laplacian energy.

mod solver;
#[cfg(test)]
mod tests;

pub use solver::{
    analyze_sheaf_cohomology, evaluate_sheaf_laplacian_energy, CellularSheaf, EdgeRestriction,
    SheafCohomologyReport, SheafEnergyReport,
};
