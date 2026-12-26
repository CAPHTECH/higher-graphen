//! Data structures and validated dense matrix primitives for real-valued cellular sheaf diffusion.

use crate::obstruction::Obstruction;
use higher_graphen_core::{CoreError, Id, Result};
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Maximum byte size allowed for any single sheaf matrix or vector allocation (128 MiB).
pub(super) const MAX_SHEAF_ALLOC_BYTES: usize = 128 * 1024 * 1024;
pub(super) const MAX_CERT_ROWS: usize = 256;
pub(super) const MAX_CERT_COLS: usize = 128;

/// Dense row-major real matrix `R^{rows x cols}`.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RealMatrix {
    /// Number of rows.
    pub rows: usize,
    /// Number of columns.
    pub cols: usize,
    /// Row-major entries of length `rows * cols`.
    pub data: Vec<f64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawRealMatrix {
    rows: usize,
    cols: usize,
    data: Vec<f64>,
}

impl<'de> Deserialize<'de> for RealMatrix {
    fn deserialize<D>(deserializer: D) -> std::result::Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let raw = RawRealMatrix::deserialize(deserializer)?;
        Self::from_row_major(raw.rows, raw.cols, raw.data).map_err(serde::de::Error::custom)
    }
}

impl RealMatrix {
    /// Creates a dense row-major matrix after checking shape, byte budget, and finiteness.
    pub fn from_row_major(rows: usize, cols: usize, data: Vec<f64>) -> Result<Self> {
        let mat = Self { rows, cols, data };
        mat.validate("sheaf.matrix")?;
        Ok(mat)
    }

    /// Creates a `dim x dim` identity matrix with checked dimension and byte-budget arithmetic.
    pub fn identity(dim: usize) -> Result<Self> {
        Self::scale(dim, 1.0)
    }

    /// Creates a `dim x dim` uniform scaling matrix `factor * I` with checked arithmetic.
    pub fn scale(dim: usize, factor: f64) -> Result<Self> {
        ensure_finite(factor, "sheaf.matrix.scale")?;
        let len = checked_len(dim, dim, "sheaf.matrix.scale")?;
        let mut data = vec![0.0; len];
        for i in 0..dim {
            let idx = checked_index(i, dim, i, "sheaf.matrix.scale")?;
            data[idx] = factor;
        }
        Ok(Self {
            rows: dim,
            cols: dim,
            data,
        })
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
        let rows = checked_vec_bytes::<f64>(row_indices.len(), "sheaf.matrix.projection")?;
        let _ = checked_vec_bytes::<f64>(cols, "sheaf.matrix.projection")?;
        let mut data = vec![0.0; checked_len(rows, cols, "sheaf.matrix.projection")?];
        for (r, &c) in row_indices.iter().enumerate() {
            if c >= cols {
                return Err(bad_field(
                    "sheaf.matrix.projection",
                    "projection column index out of bounds",
                ));
            }
            let idx = checked_index(r, cols, c, "sheaf.matrix.projection")?;
            data[idx] = 1.0;
        }
        Ok(Self { rows, cols, data })
    }

    /// Validates storage length, row/column byte budgets, and finiteness of every entry.
    pub fn validate(&self, field: &str) -> Result<()> {
        let _ = checked_vec_bytes::<f64>(self.rows, field)?;
        let _ = checked_vec_bytes::<f64>(self.cols, field)?;
        let expected = checked_len(self.rows, self.cols, field)?;
        if self.data.len() != expected {
            return Err(bad_field(field, "data length must equal rows * cols"));
        }
        if self.data.iter().any(|v| !v.is_finite()) {
            return Err(bad_field(field, "matrix entries must be finite"));
        }
        Ok(())
    }

    /// Returns entry `(row, col)` with full shape and bounds validation.
    pub fn get(&self, row: usize, col: usize) -> Result<f64> {
        self.validate("sheaf.matrix.get")?;
        if row >= self.rows || col >= self.cols {
            return Err(bad_field("sheaf.matrix.get", "matrix index out of bounds"));
        }
        let idx = checked_index(row, self.cols, col, "sheaf.matrix.get")?;
        self.data
            .get(idx)
            .copied()
            .ok_or_else(|| bad_field("sheaf.matrix.get", "matrix storage out of bounds"))
    }

    /// Returns the slice for `row` assuming `self.validate` has already succeeded.
    pub(super) fn row_slice_validated(&self, row: usize) -> &[f64] {
        if self.cols == 0 {
            return &[];
        }
        let start = row * self.cols;
        &self.data[start..start + self.cols]
    }

    /// Computes `self * x` after validating matrix storage and vector length/finiteness.
    pub fn apply(&self, x: &[f64]) -> Result<Vec<f64>> {
        self.validate("sheaf.matrix.apply")?;
        if x.len() != self.cols {
            return Err(bad_field(
                "sheaf.matrix.apply",
                "input vector length must equal matrix column count",
            ));
        }
        if x.iter().any(|v| !v.is_finite()) {
            return Err(bad_field(
                "sheaf.matrix.apply",
                "input vector entries must be finite",
            ));
        }
        let mut out = Vec::with_capacity(checked_vec_bytes::<f64>(self.rows, "sheaf.matrix")?);
        if self.cols == 0 {
            out.resize(self.rows, 0.0);
            return Ok(out);
        }
        for row in self.data.chunks_exact(self.cols) {
            let val: f64 = row.iter().zip(x.iter()).map(|(&a, &b)| a * b).sum();
            ensure_finite(val, "sheaf.matrix.apply")?;
            out.push(val);
        }
        Ok(out)
    }
}

/// Linear restriction maps `F_{u -> e}: R^{d_u} -> R^{d_e}` and
/// `F_{v -> e}: R^{d_v} -> R^{d_e}` attached to an oriented edge.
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

    /// Evaluates the Dirichlet energy `x^T L_F x`, failing cleanly on overflow.
    pub fn quadratic_form(&self, x: &[f64]) -> Result<f64> {
        let lx = self.apply(x)?;
        let energy = dot(x, &lx);
        ensure_finite(energy, "sheaf.laplacian.quadratic_form")?;
        Ok(energy)
    }
}

/// Numerical solver strategy for real-valued sheaf harmonization.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum SheafSolverKind {
    /// Jacobi-scaled damped explicit Euler sheaf diffusion on free stalks.
    DampedDiffusion,
    /// Jacobi-preconditioned Conjugate Gradient harmonic extension on `L_FF x_F = -L_FB x_B`.
    ConjugateGradient,
}

/// Terminal status of an iterative sheaf diffusion or harmonic extension solve.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum SheafSolveStatus {
    /// Recomputed true Jacobi-scaled free residual satisfied the scale-aware stopping tolerance.
    Converged,
    /// Solver reached `max_iterations` before satisfying the stopping tolerance.
    MaxIterationsReached,
    /// Solver stopped early due to numerical curvature breakdown.
    NumericalBreakdown,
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
    /// Optional explicit step size `α > 0` for `DampedDiffusion` (in Jacobi-scaled coordinates).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step_size: Option<f64>,
    /// Maximum number of solver iterations.
    #[serde(default = "default_max_iterations")]
    pub max_iterations: usize,
    /// Relative stopping tolerance on the Jacobi-scaled free residual norm.
    #[serde(default = "default_tolerance")]
    pub tolerance: f64,
    /// Minimum Dirichlet energy threshold above which certified pinned solves emit an `Obstruction`.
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

/// Per-edge disagreement witness measuring `||F_{u -> e} x_u - F_{v -> e} x_v||_2`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EdgeDisagreementWitness {
    /// Edge identifier.
    pub edge_id: Id,
    /// Tail vertex identifier.
    pub from_vertex: Id,
    /// Head vertex identifier.
    pub to_vertex: Id,
    /// Euclidean disagreement norm `||F_{u -> e} x_u - F_{v -> e} x_v||_2`.
    pub norm: f64,
    /// Squared Euclidean disagreement norm contributing to total Dirichlet energy.
    pub squared_norm: f64,
}

/// Dirichlet energy report for a concrete real-valued stalk assignment.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RealSheafEnergyReport {
    /// Total Dirichlet energy `E(x) = Σ ||F_{u -> e} x_u - F_{v -> e} x_v||_2^2`.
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
    /// Terminal solver status (`converged`, `max_iterations_reached`, or `numerical_breakdown`).
    pub status: SheafSolveStatus,
    /// Convenience flag equal to `status == SheafSolveStatus::Converged`.
    pub converged: bool,
    /// Number of solver iterations performed.
    pub iterations_used: usize,
    /// Unscaled free-coordinate residual norm `||L_FF x_F + L_FB x_B||_2`.
    pub residual_norm: f64,
    /// Scale-invariant Jacobi-preconditioned residual norm divided by the reference problem scale.
    pub relative_residual_norm: f64,
    /// Effective step size used by `DampedDiffusion`, if applicable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effective_step_size: Option<f64>,
    /// Whether non-empty Dirichlet pins constrained the solve.
    pub has_pins: bool,
    /// Conservative numerical lower bound on `E_min` (accounting for residual-formation and QR
    /// backward error) when available (`m = 0` or numerically full-column-rank QR within limits).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub certified_energy_lower_bound: Option<f64>,
    /// Obstructions emitted when a converged solve has a conservative lower bound exceeding
    /// `obstruction_eps`.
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

pub(super) fn checked_vec_bytes<T>(len: usize, field: &str) -> Result<usize> {
    let bytes = len
        .checked_mul(std::mem::size_of::<T>())
        .ok_or_else(|| bad_field(field, "allocation size overflows usize"))?;
    if bytes > isize::MAX as usize || bytes > MAX_SHEAF_ALLOC_BYTES {
        return Err(bad_field(field, "allocation size exceeds byte budget"));
    }
    Ok(len)
}

pub(super) fn checked_len(rows: usize, cols: usize, field: &str) -> Result<usize> {
    let len = rows
        .checked_mul(cols)
        .ok_or_else(|| bad_field(field, "matrix dimensions overflow usize"))?;
    checked_vec_bytes::<f64>(len, field)
}

pub(super) fn checked_index(row: usize, cols: usize, col: usize, field: &str) -> Result<usize> {
    row.checked_mul(cols)
        .and_then(|base| base.checked_add(col))
        .ok_or_else(|| bad_field(field, "matrix index overflows usize"))
}

pub(super) fn dot(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b.iter()).map(|(&x, &y)| x * y).sum()
}

pub(super) fn scaled_norm2(values: &[f64], field: &str) -> Result<f64> {
    let mut max_abs = 0.0_f64;
    for &v in values {
        ensure_finite(v, field)?;
        let a = v.abs();
        if a > max_abs {
            max_abs = a;
        }
    }
    if max_abs == 0.0 {
        return Ok(0.0);
    }
    let sum_sq: f64 = values
        .iter()
        .map(|&v| {
            let s = v / max_abs;
            s * s
        })
        .sum();
    let norm = max_abs * sum_sq.sqrt();
    ensure_finite(norm, field)?;
    Ok(norm)
}

pub(super) fn validate_config(config: &SheafDiffusionConfig) -> Result<()> {
    ensure_finite(config.damping, "sheaf.config.damping")?;
    if config.damping <= 0.0 || config.damping > 1.0 {
        return Err(bad_field(
            "sheaf.config.damping",
            "damping must be in (0, 1]",
        ));
    }
    if let Some(step) = config.step_size {
        ensure_finite(step, "sheaf.config.step_size")?;
        if step <= 0.0 {
            return Err(bad_field("sheaf.config.step_size", "step_size must be > 0"));
        }
    }
    ensure_finite(config.tolerance, "sheaf.config.tolerance")?;
    if config.tolerance < 0.0 {
        return Err(bad_field(
            "sheaf.config.tolerance",
            "tolerance must be >= 0",
        ));
    }
    ensure_finite(config.obstruction_eps, "sheaf.config.obstruction_eps")?;
    if config.obstruction_eps < 0.0 {
        return Err(bad_field(
            "sheaf.config.obstruction_eps",
            "obstruction_eps must be >= 0",
        ));
    }
    Ok(())
}

fn validate_restriction(
    sheaf: &RealCellularSheaf,
    r: &RealEdgeRestriction,
    seen_edges: &mut BTreeSet<Id>,
) -> Result<()> {
    if !seen_edges.insert(r.edge_id.clone()) {
        return Err(bad_field("sheaf.edge_id", "duplicate edge restriction id"));
    }
    let du = lookup_dim(&sheaf.vertex_stalk_dims, &r.from_vertex, "from_vertex")?;
    let dv = lookup_dim(&sheaf.vertex_stalk_dims, &r.to_vertex, "to_vertex")?;
    let de = lookup_dim(&sheaf.edge_stalk_dims, &r.edge_id, "edge_id")?;
    validate_matrix_shape(&r.from_matrix, de, du, "sheaf.from_matrix")?;
    validate_matrix_shape(&r.to_matrix, de, dv, "sheaf.to_matrix")
}

fn lookup_dim(dims: &BTreeMap<Id, usize>, id: &Id, label: &str) -> Result<usize> {
    dims.get(id)
        .copied()
        .ok_or_else(|| bad_field(&format!("sheaf.{label}"), "missing stalk dimension"))
}

fn validate_matrix_shape(mat: &RealMatrix, rows: usize, cols: usize, field: &str) -> Result<()> {
    mat.validate(field)?;
    if mat.rows != rows || mat.cols != cols {
        return Err(bad_field(
            field,
            "matrix shape must match (edge_dim, vertex_dim)",
        ));
    }
    Ok(())
}

pub(super) fn validate_sheaf(sheaf: &RealCellularSheaf) -> Result<()> {
    let mut seen_edges = BTreeSet::new();
    for r in &sheaf.restrictions {
        validate_restriction(sheaf, r, &mut seen_edges)?;
    }
    Ok(())
}

pub(super) fn validate_assignment_map(
    sheaf: &RealCellularSheaf,
    assignment: &BTreeMap<Id, Vec<f64>>,
    field: &str,
    require_all: bool,
) -> Result<()> {
    for (vid, vec) in assignment {
        let dim = *sheaf
            .vertex_stalk_dims
            .get(vid)
            .ok_or_else(|| bad_field(field, "assignment references unknown vertex"))?;
        if vec.len() != dim {
            return Err(bad_field(
                field,
                "stalk vector length must match vertex stalk dim",
            ));
        }
        if vec.iter().any(|v| !v.is_finite()) {
            return Err(bad_field(field, "stalk vector entries must be finite"));
        }
    }
    if require_all && assignment.len() != sheaf.vertex_stalk_dims.len() {
        return Err(bad_field(
            field,
            "assignment must include every vertex in sheaf",
        ));
    }
    Ok(())
}

fn apply_householder(col: &mut [f64], v: &[f64], start: usize) {
    let v_dot = dot(v, v);
    if v_dot == 0.0 {
        return;
    }
    let proj = dot(v, &col[start..]);
    let factor = 2.0 * proj / v_dot;
    for (dst, &vi) in col[start..].iter_mut().zip(v.iter()) {
        *dst -= factor * vi;
    }
}

fn r_inv_frob_norm(cols: &[Vec<f64>], rank: usize) -> Result<Option<(f64, f64)>> {
    let mut r_entries = Vec::new();
    for (c, col) in cols.iter().take(rank).enumerate() {
        r_entries.extend_from_slice(&col[..=c]);
    }
    let r_frob = scaled_norm2(&r_entries, "sheaf.cert")?;
    let mut inv_col_norms = Vec::with_capacity(rank);
    for j in 0..rank {
        let mut z = vec![0.0; rank];
        z[j] = 1.0;
        for i in (0..rank).rev() {
            let mut sum = z[i];
            for k in (i + 1)..rank {
                sum -= cols[k][i] * z[k];
            }
            let diag = cols[i][i];
            if diag == 0.0 || !diag.is_finite() {
                return Ok(None);
            }
            z[i] = sum / diag;
            ensure_finite(z[i], "sheaf.cert")?;
        }
        inv_col_norms.push(scaled_norm2(&z, "sheaf.cert")?);
    }
    let inv_frob = scaled_norm2(&inv_col_norms, "sheaf.cert")?;
    Ok(Some((r_frob, inv_frob)))
}

fn factor_pivoted_qr(cols: &mut [Vec<f64>], rhs: &mut [f64], k: usize) -> Result<usize> {
    let m = cols.len();
    for step in 0..m.min(k) {
        let mut piv = step;
        let mut max_norm = 0.0_f64;
        for (j, col) in cols.iter().enumerate().skip(step) {
            let nrm = scaled_norm2(&col[step..k], "sheaf.cert")?;
            if nrm > max_norm {
                max_norm = nrm;
                piv = j;
            }
        }
        if max_norm == 0.0 {
            return Ok(step);
        }
        cols.swap(step, piv);
        let mut v = cols[step][step..k].to_vec();
        let sign = if v[0] >= 0.0 { 1.0 } else { -1.0 };
        v[0] += sign * max_norm;
        for col in cols.iter_mut().skip(step) {
            apply_householder(col, &v, step);
        }
        apply_householder(rhs, &v, step);
    }
    Ok(m.min(k))
}

pub(super) struct NormAccum {
    max_abs: f64,
    sum_sq: f64,
}

impl NormAccum {
    pub(super) fn new() -> Self {
        Self {
            max_abs: 0.0,
            sum_sq: 0.0,
        }
    }

    pub(super) fn push(&mut self, value: f64) {
        let a = value.abs();
        if a == 0.0 {
            return;
        }
        if a > self.max_abs {
            let ratio = self.max_abs / a;
            self.sum_sq = self.sum_sq * ratio * ratio + 1.0;
            self.max_abs = a;
        } else {
            let ratio = a / self.max_abs;
            self.sum_sq += ratio * ratio;
        }
    }

    pub(super) fn finish(self) -> Option<f64> {
        let norm = self.max_abs * self.sum_sq.sqrt();
        norm.is_finite().then_some(norm)
    }
}

pub(super) fn row_residual_err(
    row_u: &[f64],
    x_u: &[f64],
    row_v: &[f64],
    x_v: &[f64],
) -> Option<f64> {
    let mut abs_sum = 0.0_f64;
    for (&m, &x) in row_u.iter().zip(x_u.iter()) {
        abs_sum += (m * x).abs();
    }
    for (&m, &x) in row_v.iter().zip(x_v.iter()) {
        abs_sum += (m * x).abs();
    }
    let scale = row_u.len() as f64 + row_v.len() as f64 + 2.0;
    let err = scale * f64::EPSILON * abs_sum;
    err.is_finite().then_some(err)
}

pub(super) fn bounded_cert_row_count(row_counts: impl IntoIterator<Item = usize>) -> Option<usize> {
    let mut total = 0usize;
    for rows in row_counts {
        total = total.checked_add(rows)?;
        if total > MAX_CERT_ROWS {
            return None;
        }
    }
    Some(total)
}

pub(super) fn cert_norm_gamma(count: usize) -> Option<f64> {
    let factor = (count.checked_add(4)?) as f64 * f64::EPSILON;
    if !factor.is_finite() || factor >= 0.5 {
        return None;
    }
    Some(factor / (1.0 - factor))
}

fn downward_square_lower_bound(lb_res: f64) -> Option<f64> {
    if !lb_res.is_finite() {
        return None;
    }
    if lb_res <= 0.0 {
        return Some(0.0);
    }
    let sq = (lb_res * lb_res) * (1.0 - 2.0 * f64::EPSILON);
    if !sq.is_finite() {
        return None;
    }
    if sq == 0.0 || !sq.is_normal() {
        return Some(0.0);
    }
    Some(f64::from_bits(sq.to_bits() - 1))
}

pub(super) fn all_pinned_lower_bound(
    r_norm: f64,
    delta_norm: f64,
    total_rows: usize,
) -> Option<f64> {
    let gamma = cert_norm_gamma(total_rows)?;
    let delta_ub = delta_norm / (1.0 - gamma);
    let total_err = gamma * r_norm + delta_ub;
    if !total_err.is_finite() {
        return None;
    }
    let lb_res = (r_norm - total_err).max(0.0);
    downward_square_lower_bound(lb_res)
}

pub(super) fn certify_qr_lower_bound(
    mut cols: Vec<Vec<f64>>,
    mut rhs: Vec<f64>,
    m: usize,
    k: usize,
    delta_e_norm: f64,
) -> Result<Option<f64>> {
    let e_norm = scaled_norm2(&rhs, "sheaf.cert")?;
    let rank = factor_pivoted_qr(&mut cols, &mut rhs, k)?;
    if rank < m {
        return Ok(None);
    }
    let Some((r_frob, inv_frob)) = r_inv_frob_norm(&cols, rank)? else {
        return Ok(None);
    };
    let Some(gamma) = cert_norm_gamma(k) else {
        return Ok(None);
    };
    let q2_norm = scaled_norm2(&rhs[rank..k], "sheaf.cert")?;
    let delta_ub = delta_e_norm / (1.0 - gamma);
    let cond = r_frob * inv_frob;
    let back_err = 64.0 * f64::EPSILON * (k + rank) as f64 * cond * e_norm;
    let total_err = back_err + delta_ub;
    if !cond.is_finite() || !total_err.is_finite() {
        return Ok(None);
    }
    let lb_res = (q2_norm - total_err).max(0.0);
    Ok(downward_square_lower_bound(lb_res))
}

#[cfg(test)]
mod tests {
    use super::{
        all_pinned_lower_bound, bounded_cert_row_count, cert_norm_gamma,
        downward_square_lower_bound,
    };

    #[test]
    fn bounded_cert_row_count_and_norm_gamma_guard_limits() {
        assert_eq!(bounded_cert_row_count([usize::MAX, 1]), None);
        assert_eq!(bounded_cert_row_count([256]), Some(256));
        assert_eq!(bounded_cert_row_count([256, 1]), None);
        assert_eq!(bounded_cert_row_count([100, 156]), Some(256));
        assert_eq!(cert_norm_gamma(usize::MAX), None);
        if let Ok(n) = usize::try_from(1u64 << 52) {
            assert_eq!(cert_norm_gamma(n), None);
        }
        let lb = all_pinned_lower_bound(1.0 + 32.0 * f64::EPSILON, 4.0 * f64::EPSILON, 65)
            .expect("finite bound");
        assert!(lb <= 1.0 + 36.0 * f64::EPSILON);
        assert_eq!(all_pinned_lower_bound(1.0, f64::MAX, 1), None);
        let sub_r = 1.25 * 2.0_f64.powi(-537);
        assert_eq!(downward_square_lower_bound(sub_r), Some(0.0));
        assert_eq!(all_pinned_lower_bound(sub_r, 0.0, 1), Some(0.0));
    }
}
