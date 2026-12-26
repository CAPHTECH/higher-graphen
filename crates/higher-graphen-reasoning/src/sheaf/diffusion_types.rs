//! Data structures and dense matrix primitives for real-valued cellular sheaf diffusion.

use crate::obstruction::Obstruction;
use higher_graphen_core::{CoreError, Id, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Dense row-major real matrix `R^{rows x cols}`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RealMatrix {
    /// Number of rows.
    pub rows: usize,
    /// Number of columns.
    pub cols: usize,
    /// Row-major entries of length `rows * cols`.
    pub data: Vec<f64>,
}

impl RealMatrix {
    /// Creates a dense row-major matrix after checking shape and finiteness.
    pub fn from_row_major(rows: usize, cols: usize, data: Vec<f64>) -> Result<Self> {
        let mat = Self { rows, cols, data };
        mat.validate("sheaf.matrix")?;
        Ok(mat)
    }

    /// Creates a `dim x dim` identity matrix.
    pub fn identity(dim: usize) -> Self {
        Self::scale_unchecked(dim, 1.0)
    }

    /// Creates a `dim x dim` uniform scaling matrix `factor * I`.
    pub fn scale(dim: usize, factor: f64) -> Result<Self> {
        ensure_finite(factor, "sheaf.matrix.scale")?;
        Ok(Self::scale_unchecked(dim, factor))
    }

    /// Creates a `2 x 2` counter-clockwise rotation matrix by `angle_rad`.
    pub fn rotation_2d(angle_rad: f64) -> Result<Self> {
        ensure_finite(angle_rad, "sheaf.matrix.rotation_2d")?;
        let c = angle_rad.cos();
        let s = angle_rad.sin();
        Ok(Self {
            rows: 2,
            cols: 2,
            data: vec![c, -s, s, c],
        })
    }

    /// Creates a coordinate projection matrix selecting `row_indices` from `R^{cols}`.
    pub fn projection(cols: usize, row_indices: &[usize]) -> Result<Self> {
        let rows = row_indices.len();
        let mut data = vec![0.0; checked_len(rows, cols, "sheaf.matrix.projection")?];
        for (r, &c) in row_indices.iter().enumerate() {
            if c >= cols {
                return Err(bad_field(
                    "sheaf.matrix.projection",
                    "projection column index out of bounds",
                ));
            }
            data[r * cols + c] = 1.0;
        }
        Ok(Self { rows, cols, data })
    }

    /// Validates storage length and finiteness of every entry.
    pub fn validate(&self, field: &str) -> Result<()> {
        let expected = checked_len(self.rows, self.cols, field)?;
        if self.data.len() != expected {
            return Err(bad_field(field, "data length must equal rows * cols"));
        }
        if self.data.iter().any(|v| !v.is_finite()) {
            return Err(bad_field(field, "matrix entries must be finite"));
        }
        Ok(())
    }

    /// Returns entry `(row, col)`.
    #[inline]
    pub fn get(&self, row: usize, col: usize) -> f64 {
        self.data[row * self.cols + col]
    }

    /// Computes `self * x`, returning an error when `x.len() != self.cols`.
    pub fn apply(&self, x: &[f64]) -> Result<Vec<f64>> {
        if x.len() != self.cols {
            return Err(bad_field(
                "sheaf.matrix.apply",
                "input vector length must equal matrix column count",
            ));
        }
        let mut out = vec![0.0; self.rows];
        for (r, slot) in out.iter_mut().enumerate() {
            let row = &self.data[r * self.cols..(r + 1) * self.cols];
            *slot = row.iter().zip(x.iter()).map(|(&a, &b)| a * b).sum();
        }
        Ok(out)
    }

    fn scale_unchecked(dim: usize, factor: f64) -> Self {
        let mut data = vec![0.0; dim * dim];
        for i in 0..dim {
            data[i * dim + i] = factor;
        }
        Self {
            rows: dim,
            cols: dim,
            data,
        }
    }
}

/// Linear restriction maps `F_{u <- e}: R^{d_u} -> R^{d_e}` and
/// `F_{v <- e}: R^{d_v} -> R^{d_e}` attached to an oriented edge.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RealEdgeRestriction {
    /// Unique edge identifier.
    pub edge_id: Id,
    /// Tail vertex identifier.
    pub from_vertex: Id,
    /// Head vertex identifier.
    pub to_vertex: Id,
    /// Restriction map from `from_vertex` stalk to `edge_id` stalk (`d_e x d_u`).
    pub from_matrix: RealMatrix,
    /// Restriction map from `to_vertex` stalk to `edge_id` stalk (`d_e x d_v`).
    pub to_matrix: RealMatrix,
}

/// Finite real-valued cellular sheaf over a 1-complex with Euclidean vector stalks.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RealCellularSheaf {
    /// Owning space identifier.
    pub space_id: Id,
    /// Stalk dimension `d_v` at each vertex.
    pub vertex_stalk_dims: BTreeMap<Id, usize>,
    /// Stalk dimension `d_e` at each edge.
    pub edge_stalk_dims: BTreeMap<Id, usize>,
    /// Edge restriction maps.
    pub restrictions: Vec<RealEdgeRestriction>,
}

/// Assembled symmetric positive semi-definite sheaf Laplacian `L_F = δ^T δ`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SheafLaplacian {
    /// Ordered mapping from vertex identifier to `(offset, dimension)` in the global vector.
    pub vertex_offsets: BTreeMap<Id, (usize, usize)>,
    /// Dense symmetric PSD matrix `L_F = δ^T δ`.
    pub matrix: RealMatrix,
}

impl SheafLaplacian {
    /// Applies the sheaf Laplacian to a packed global stalk vector.
    pub fn apply(&self, x: &[f64]) -> Result<Vec<f64>> {
        self.matrix.apply(x)
    }

    /// Evaluates the Dirichlet energy `x^T L_F x`.
    pub fn quadratic_form(&self, x: &[f64]) -> Result<f64> {
        let lx = self.apply(x)?;
        Ok(dot(x, &lx))
    }
}

/// Numerical solver strategy for real-valued sheaf harmonization.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SheafSolverKind {
    /// Damped explicit Euler sheaf diffusion on free stalks.
    DampedDiffusion,
    /// Conjugate Gradient harmonic extension solving `L_FF x_F = -L_FB x_B`.
    ConjugateGradient,
}

/// Solver parameters for sheaf diffusion and Dirichlet harmonic extension.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SheafDiffusionConfig {
    /// Selected solver algorithm.
    pub solver: SheafSolverKind,
    /// Damping factor in `(0, 1]` used with the Gershgorin bound when `step_size` is `None`.
    #[serde(default = "default_damping")]
    pub damping: f64,
    /// Optional explicit step size `α > 0` for `DampedDiffusion`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step_size: Option<f64>,
    /// Maximum number of solver iterations.
    #[serde(default = "default_max_iterations")]
    pub max_iterations: usize,
    /// Stopping tolerance on the free-coordinate residual norm `||L_FF x_F + L_FB x_B||_2`.
    #[serde(default = "default_tolerance")]
    pub tolerance: f64,
    /// Minimum Dirichlet energy threshold above which pinned constraints emit an `Obstruction`.
    #[serde(default = "default_obstruction_eps")]
    pub obstruction_eps: f64,
}

impl Default for SheafDiffusionConfig {
    fn default() -> Self {
        Self {
            solver: SheafSolverKind::ConjugateGradient,
            damping: default_damping(),
            step_size: None,
            max_iterations: default_max_iterations(),
            tolerance: default_tolerance(),
            obstruction_eps: default_obstruction_eps(),
        }
    }
}

/// Input bundle for real-valued sheaf diffusion and Dirichlet harmonic extension.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SheafDiffusionInput {
    /// Real-valued cellular sheaf definition.
    pub sheaf: RealCellularSheaf,
    /// Optional initial stalk assignment (omitted vertices default to zero).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub initial_assignment: BTreeMap<Id, Vec<f64>>,
    /// Pinned boundary stalks held fixed throughout the solve.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub dirichlet_pins: BTreeMap<Id, Vec<f64>>,
    /// Solver configuration.
    #[serde(default)]
    pub config: SheafDiffusionConfig,
}

/// Per-edge disagreement witness measuring `||F_{u<-e} x_u - F_{v<-e} x_v||_2`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EdgeDisagreementWitness {
    /// Edge identifier.
    pub edge_id: Id,
    /// Tail vertex identifier.
    pub from_vertex: Id,
    /// Head vertex identifier.
    pub to_vertex: Id,
    /// Euclidean disagreement norm `||F_{u<-e} x_u - F_{v<-e} x_v||_2`.
    pub norm: f64,
    /// Squared Euclidean disagreement norm contributing to total Dirichlet energy.
    pub squared_norm: f64,
}

/// Dirichlet energy report for a concrete real-valued stalk assignment.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RealSheafEnergyReport {
    /// Total Dirichlet energy `E(x) = Σ ||F_{u<-e} x_u - F_{v<-e} x_v||_2^2`.
    pub total_energy: f64,
    /// Edge disagreement witnesses sorted by descending `norm`, then ascending `edge_id`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub edge_disagreements: Vec<EdgeDisagreementWitness>,
}

/// Output report for real-valued sheaf diffusion and Dirichlet harmonic extension.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SheafDiffusionReport {
    /// Final converged (or last-iterate) stalk values per vertex.
    pub stalk_values: BTreeMap<Id, Vec<f64>>,
    /// Residual Dirichlet energy `E(x) = x^T L_F x = ||δ x||_2^2`.
    pub dirichlet_energy: f64,
    /// Edge disagreement witnesses sorted by descending `norm`, then ascending `edge_id`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub edge_disagreements: Vec<EdgeDisagreementWitness>,
    /// Solver algorithm executed.
    pub solver: SheafSolverKind,
    /// Whether the free-coordinate residual reached `<= config.tolerance`.
    pub converged: bool,
    /// Number of solver iterations performed.
    pub iterations_used: usize,
    /// Final free-coordinate residual norm `||L_FF x_F + L_FB x_B||_2`.
    pub residual_norm: f64,
    /// Effective step size used by `DampedDiffusion`, if applicable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effective_step_size: Option<f64>,
    /// Whether non-empty Dirichlet pins constrained the solve.
    pub has_pins: bool,
    /// Obstructions emitted when converged pinned constraints retain energy `> obstruction_eps`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub obstructions: Vec<Obstruction>,
}

fn default_damping() -> f64 {
    0.9
}

fn default_max_iterations() -> usize {
    1000
}

fn default_tolerance() -> f64 {
    1e-10
}

fn default_obstruction_eps() -> f64 {
    1e-6
}

pub(super) fn bad_field(field: &str, reason: &str) -> CoreError {
    CoreError::MalformedField {
        field: field.to_owned(),
        reason: reason.to_owned(),
    }
}

pub(super) fn ensure_finite(value: f64, field: &str) -> Result<()> {
    if !value.is_finite() {
        return Err(bad_field(field, "value must be finite"));
    }
    Ok(())
}

pub(super) fn checked_len(rows: usize, cols: usize, field: &str) -> Result<usize> {
    rows.checked_mul(cols)
        .ok_or_else(|| bad_field(field, "matrix dimensions overflow usize"))
}

pub(super) fn dot(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b.iter()).map(|(&x, &y)| x * y).sum()
}
