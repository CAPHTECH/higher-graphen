//! Real-valued cellular sheaf Laplacian, damped diffusion, and Dirichlet harmonic extension.

use super::diffusion_types::{bad_field, checked_len, dot, ensure_finite, scaled_norm2};
pub use super::diffusion_types::{
    EdgeDisagreementWitness, RealCellularSheaf, RealEdgeRestriction, RealMatrix,
    RealSheafEnergyReport, SheafDiffusionConfig, SheafDiffusionInput, SheafDiffusionReport,
    SheafLaplacian, SheafSolveStatus, SheafSolverKind,
};
use crate::obstruction::{Counterexample, Obstruction, ObstructionExplanation, ObstructionType};
use higher_graphen_core::{Confidence, Id, Provenance, Result, Severity, SourceKind, SourceRef};
use std::collections::{BTreeMap, BTreeSet};

const CERTIFICATION_TOL_CAP: f64 = 1e-6;
const CG_BREAKDOWN_RATIO: f64 = 1e-30;

struct SheafLayout<'a> {
    v_offsets: BTreeMap<Id, (usize, usize)>,
    total_dim: usize,
    ordered_edges: Vec<&'a RealEdgeRestriction>,
}

struct JacobiScaling {
    col_norms: Vec<f64>,
    active: Vec<bool>,
}

struct SolverOutcome {
    status: SheafSolveStatus,
    iterations_used: usize,
    residual_norm: f64,
    relative_residual_norm: f64,
    effective_step_size: Option<f64>,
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

fn validate_sheaf(sheaf: &RealCellularSheaf) -> Result<()> {
    let mut seen_edges = BTreeSet::new();
    for r in &sheaf.restrictions {
        validate_restriction(sheaf, r, &mut seen_edges)?;
    }
    Ok(())
}

fn validate_config(config: &SheafDiffusionConfig) -> Result<()> {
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

fn validate_assignment_map(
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

fn build_layout(sheaf: &RealCellularSheaf) -> Result<SheafLayout<'_>> {
    let mut v_offsets = BTreeMap::new();
    let mut total_dim = 0usize;
    for (vid, &dim) in &sheaf.vertex_stalk_dims {
        v_offsets.insert(vid.clone(), (total_dim, dim));
        total_dim = total_dim
            .checked_add(dim)
            .ok_or_else(|| bad_field("sheaf.vertex_stalk_dims", "total dimension overflow"))?;
    }
    let mut by_edge: BTreeMap<&Id, &RealEdgeRestriction> = BTreeMap::new();
    for r in &sheaf.restrictions {
        by_edge.insert(&r.edge_id, r);
    }
    Ok(SheafLayout {
        v_offsets,
        total_dim,
        ordered_edges: by_edge.into_values().collect(),
    })
}

fn pack_state(
    layout: &SheafLayout<'_>,
    initial: &BTreeMap<Id, Vec<f64>>,
    pins: &BTreeMap<Id, Vec<f64>>,
) -> (Vec<f64>, Vec<bool>) {
    let mut x = vec![0.0; layout.total_dim];
    let mut pinned_mask = vec![false; layout.total_dim];
    for (vid, &(start, dim)) in &layout.v_offsets {
        if let Some(vals) = initial.get(vid) {
            x[start..start + dim].copy_from_slice(vals);
        }
        if let Some(vals) = pins.get(vid) {
            x[start..start + dim].copy_from_slice(vals);
            for flag in &mut pinned_mask[start..start + dim] {
                *flag = true;
            }
        }
    }
    (x, pinned_mask)
}

fn unpack_state(layout: &SheafLayout<'_>, x: &[f64]) -> BTreeMap<Id, Vec<f64>> {
    layout
        .v_offsets
        .iter()
        .map(|(vid, &(start, dim))| (vid.clone(), x[start..start + dim].to_vec()))
        .collect()
}

fn add_edge_residual(buf: &mut [f64], mat: &RealMatrix, x_slice: &[f64], sign: f64) -> Result<()> {
    if mat.cols == 0 {
        return Ok(());
    }
    for (slot, row) in buf.iter_mut().zip(mat.data.chunks_exact(mat.cols)) {
        let val: f64 = row.iter().zip(x_slice.iter()).map(|(&m, &x)| m * x).sum();
        *slot += sign * val;
        ensure_finite(*slot, "sheaf.edge_residual")?;
    }
    Ok(())
}

fn add_transpose_action(
    out_slice: &mut [f64],
    mat: &RealMatrix,
    edge_vec: &[f64],
    sign: f64,
) -> Result<()> {
    if mat.cols == 0 {
        return Ok(());
    }
    for (&ev, row) in edge_vec.iter().zip(mat.data.chunks_exact(mat.cols)) {
        let scaled = sign * ev;
        for (dst, &m) in out_slice.iter_mut().zip(row.iter()) {
            *dst += scaled * m;
            ensure_finite(*dst, "sheaf.laplacian_apply")?;
        }
    }
    Ok(())
}

fn compute_edge_diff(
    layout: &SheafLayout<'_>,
    r: &RealEdgeRestriction,
    x: &[f64],
) -> Result<Vec<f64>> {
    let (su, du) = layout.v_offsets[&r.from_vertex];
    let (sv, dv) = layout.v_offsets[&r.to_vertex];
    let mut diff = vec![0.0; r.from_matrix.rows];
    add_edge_residual(&mut diff, &r.from_matrix, &x[su..su + du], 1.0)?;
    add_edge_residual(&mut diff, &r.to_matrix, &x[sv..sv + dv], -1.0)?;
    Ok(diff)
}

fn apply_laplacian_and_edge_norm(layout: &SheafLayout<'_>, x: &[f64]) -> Result<(Vec<f64>, f64)> {
    let mut lx = vec![0.0; layout.total_dim];
    let mut edge_norms = Vec::with_capacity(layout.ordered_edges.len());
    for r in &layout.ordered_edges {
        let (su, du) = layout.v_offsets[&r.from_vertex];
        let (sv, dv) = layout.v_offsets[&r.to_vertex];
        let diff = compute_edge_diff(layout, r, x)?;
        edge_norms.push(scaled_norm2(&diff, "sheaf.edge_residual")?);
        add_transpose_action(&mut lx[su..su + du], &r.from_matrix, &diff, 1.0)?;
        add_transpose_action(&mut lx[sv..sv + dv], &r.to_matrix, &diff, -1.0)?;
    }
    let total_edge_norm = scaled_norm2(&edge_norms, "sheaf.edge_residual")?;
    Ok((lx, total_edge_norm))
}

fn edge_row_entries(
    layout: &SheafLayout<'_>,
    r: &RealEdgeRestriction,
    row_idx: usize,
) -> Result<Vec<(usize, f64)>> {
    let (su, du) = layout.v_offsets[&r.from_vertex];
    let (sv, dv) = layout.v_offsets[&r.to_vertex];
    let mut combined: BTreeMap<usize, f64> = BTreeMap::new();
    for c in 0..du {
        let v = r.from_matrix.get(row_idx, c)?;
        if v != 0.0 {
            *combined.entry(su + c).or_insert(0.0) += v;
        }
    }
    for c in 0..dv {
        let v = r.to_matrix.get(row_idx, c)?;
        if v != 0.0 {
            let entry = combined.entry(sv + c).or_insert(0.0);
            *entry -= v;
            ensure_finite(*entry, "sheaf.coboundary")?;
        }
    }
    Ok(combined.into_iter().filter(|&(_, v)| v != 0.0).collect())
}

fn update_col_max(max_abs: &mut [f64], entries: &[(usize, f64)]) {
    for &(col, val) in entries {
        let a = val.abs();
        if a > max_abs[col] {
            max_abs[col] = a;
        }
    }
}

fn update_col_sum_sq(sum_sq: &mut [f64], max_abs: &[f64], entries: &[(usize, f64)]) {
    for &(col, val) in entries {
        if max_abs[col] > 0.0 {
            let s = val / max_abs[col];
            sum_sq[col] += s * s;
        }
    }
}

fn compute_jacobi_scaling(layout: &SheafLayout<'_>, pinned: &[bool]) -> Result<JacobiScaling> {
    let n = layout.total_dim;
    let mut max_abs = vec![0.0; n];
    let mut sum_sq = vec![0.0; n];
    let mut rows = Vec::new();
    for r in &layout.ordered_edges {
        for row_idx in 0..r.from_matrix.rows {
            let entries = edge_row_entries(layout, r, row_idx)?;
            update_col_max(&mut max_abs, &entries);
            rows.push(entries);
        }
    }
    for entries in &rows {
        update_col_sum_sq(&mut sum_sq, &max_abs, entries);
    }
    let mut col_norms = vec![0.0; n];
    let mut active = vec![false; n];
    for i in 0..n {
        let norm = max_abs[i] * sum_sq[i].sqrt();
        ensure_finite(norm, "sheaf.jacobi_scaling")?;
        col_norms[i] = norm;
        active[i] = !pinned[i] && norm > 0.0;
    }
    Ok(JacobiScaling { col_norms, active })
}

fn gershgorin_scaled_bound(layout: &SheafLayout<'_>, jacobi: &JacobiScaling) -> Result<f64> {
    let mut row_bounds = vec![0.0; layout.total_dim];
    for r in &layout.ordered_edges {
        for row_idx in 0..r.from_matrix.rows {
            let entries = edge_row_entries(layout, r, row_idx)?;
            let row_abs_sum: f64 = entries
                .iter()
                .filter(|&&(col, _)| jacobi.active[col])
                .map(|&(col, val)| (val / jacobi.col_norms[col]).abs())
                .sum();
            for &(col, val) in &entries {
                if jacobi.active[col] {
                    row_bounds[col] += (val / jacobi.col_norms[col]).abs() * row_abs_sum;
                    ensure_finite(row_bounds[col], "sheaf.gershgorin_bound")?;
                }
            }
        }
    }
    Ok(row_bounds.into_iter().fold(0.0_f64, f64::max))
}

fn add_outer_row(mat: &mut [f64], n: usize, row_entries: &[(usize, f64)]) -> Result<()> {
    for &(ci, vi) in row_entries {
        let base = ci * n;
        for &(cj, vj) in row_entries {
            let prod = vi * vj;
            ensure_finite(prod, "sheaf.laplacian")?;
            let sum = mat[base + cj] + prod;
            ensure_finite(sum, "sheaf.laplacian")?;
            mat[base + cj] = sum;
        }
    }
    Ok(())
}

/// Assembles the dense symmetric positive semi-definite sheaf Laplacian `L_F = δ^T δ`.
pub fn assemble_sheaf_laplacian(sheaf: &RealCellularSheaf) -> Result<SheafLaplacian> {
    validate_sheaf(sheaf)?;
    let layout = build_layout(sheaf)?;
    let n = layout.total_dim;
    let mut data = vec![0.0; checked_len(n, n, "sheaf.laplacian")?];
    for r in &layout.ordered_edges {
        for row_idx in 0..r.from_matrix.rows {
            let entries = edge_row_entries(&layout, r, row_idx)?;
            add_outer_row(&mut data, n, &entries)?;
        }
    }
    Ok(SheafLaplacian {
        vertex_offsets: layout.v_offsets,
        matrix: RealMatrix::from_row_major(n, n, data)?,
    })
}

fn evaluate_energy_packed(
    layout: &SheafLayout<'_>,
    x: &[f64],
) -> Result<(f64, Vec<EdgeDisagreementWitness>)> {
    let mut total_energy = 0.0;
    let mut witnesses = Vec::with_capacity(layout.ordered_edges.len());
    for r in &layout.ordered_edges {
        let diff = compute_edge_diff(layout, r, x)?;
        let norm = scaled_norm2(&diff, "sheaf.edge_disagreement")?;
        let squared_norm = norm * norm;
        ensure_finite(squared_norm, "sheaf.dirichlet_energy")?;
        total_energy += squared_norm;
        ensure_finite(total_energy, "sheaf.dirichlet_energy")?;
        witnesses.push(EdgeDisagreementWitness {
            edge_id: r.edge_id.clone(),
            from_vertex: r.from_vertex.clone(),
            to_vertex: r.to_vertex.clone(),
            norm,
            squared_norm,
        });
    }
    witnesses.sort_by(|a, b| {
        b.norm
            .total_cmp(&a.norm)
            .then_with(|| a.edge_id.cmp(&b.edge_id))
    });
    Ok((total_energy, witnesses))
}

/// Evaluates the continuous sheaf Dirichlet energy and sorted edge disagreement witnesses.
pub fn evaluate_real_sheaf_energy(
    sheaf: &RealCellularSheaf,
    assignment: &BTreeMap<Id, Vec<f64>>,
) -> Result<RealSheafEnergyReport> {
    validate_sheaf(sheaf)?;
    validate_assignment_map(sheaf, assignment, "sheaf.assignment", true)?;
    let layout = build_layout(sheaf)?;
    let empty_pins = BTreeMap::new();
    let (x, _) = pack_state(&layout, assignment, &empty_pins);
    let (total_energy, edge_disagreements) = evaluate_energy_packed(&layout, &x)?;
    Ok(RealSheafEnergyReport {
        total_energy,
        edge_disagreements,
    })
}

fn scaled_residual(
    layout: &SheafLayout<'_>,
    x: &[f64],
    jacobi: &JacobiScaling,
) -> Result<(Vec<f64>, f64, f64)> {
    let (lx, edge_norm) = apply_laplacian_and_edge_norm(layout, x)?;
    let mut r_scaled = vec![0.0; layout.total_dim];
    let mut r_unscaled = vec![0.0; layout.total_dim];
    for i in 0..layout.total_dim {
        if jacobi.active[i] {
            r_unscaled[i] = -lx[i];
            let scaled = -lx[i] / jacobi.col_norms[i];
            ensure_finite(scaled, "sheaf.scaled_residual")?;
            r_scaled[i] = scaled;
        }
    }
    let unscaled_norm = scaled_norm2(&r_unscaled, "sheaf.residual_norm")?;
    Ok((r_scaled, unscaled_norm, edge_norm))
}

fn apply_scaled_laplacian(
    layout: &SheafLayout<'_>,
    p_hat: &[f64],
    jacobi: &JacobiScaling,
) -> Result<Vec<f64>> {
    let mut u = vec![0.0; layout.total_dim];
    for i in 0..layout.total_dim {
        if jacobi.active[i] {
            let val = p_hat[i] / jacobi.col_norms[i];
            ensure_finite(val, "sheaf.solver.scale")?;
            u[i] = val;
        }
    }
    let (lu, _) = apply_laplacian_and_edge_norm(layout, &u)?;
    let mut out = vec![0.0; layout.total_dim];
    for i in 0..layout.total_dim {
        if jacobi.active[i] {
            let val = lu[i] / jacobi.col_norms[i];
            ensure_finite(val, "sheaf.solver.scale")?;
            out[i] = val;
        }
    }
    Ok(out)
}

fn relative_residual(r_scaled_norm: f64, ref_scale: f64) -> f64 {
    if ref_scale == 0.0 {
        0.0
    } else {
        r_scaled_norm / ref_scale
    }
}

fn finalize_outcome(
    layout: &SheafLayout<'_>,
    x: &[f64],
    jacobi: &JacobiScaling,
    ref_scale: f64,
    status: SheafSolveStatus,
    iterations_used: usize,
    effective_step_size: Option<f64>,
) -> Result<SolverOutcome> {
    let (r_scaled, residual_norm, _) = scaled_residual(layout, x, jacobi)?;
    let r_scaled_norm = scaled_norm2(&r_scaled, "sheaf.scaled_residual")?;
    let rel = relative_residual(r_scaled_norm, ref_scale);
    ensure_finite(rel, "sheaf.relative_residual_norm")?;
    Ok(SolverOutcome {
        status,
        iterations_used,
        residual_norm,
        relative_residual_norm: rel,
        effective_step_size,
    })
}

fn run_damped_diffusion(
    layout: &SheafLayout<'_>,
    x: &mut [f64],
    jacobi: &JacobiScaling,
    config: &SheafDiffusionConfig,
) -> Result<SolverOutcome> {
    let step = match config.step_size {
        Some(s) => s,
        None => {
            let bound = gershgorin_scaled_bound(layout, jacobi)?;
            if bound == 0.0 {
                0.0
            } else {
                config.damping / bound
            }
        }
    };
    let (mut r, _, e0_norm) = scaled_residual(layout, x, jacobi)?;
    let mut r_norm = scaled_norm2(&r, "sheaf.scaled_residual")?;
    let ref_scale = r_norm.max(e0_norm);
    let mut iters = 0usize;
    while relative_residual(r_norm, ref_scale) > config.tolerance && iters < config.max_iterations {
        for i in 0..x.len() {
            if jacobi.active[i] {
                let delta = (step * r[i]) / jacobi.col_norms[i];
                let next = x[i] + delta;
                ensure_finite(next, "sheaf.config.step_size")?;
                x[i] = next;
            }
        }
        (r, _, _) = scaled_residual(layout, x, jacobi)?;
        r_norm = scaled_norm2(&r, "sheaf.scaled_residual")?;
        iters += 1;
    }
    let status = if relative_residual(r_norm, ref_scale) <= config.tolerance {
        SheafSolveStatus::Converged
    } else {
        SheafSolveStatus::MaxIterationsReached
    };
    finalize_outcome(layout, x, jacobi, ref_scale, status, iters, Some(step))
}

fn cg_step(
    layout: &SheafLayout<'_>,
    x: &mut [f64],
    r: &mut [f64],
    p: &mut [f64],
    r_norm: f64,
    jacobi: &JacobiScaling,
) -> Result<Option<f64>> {
    let p_norm = scaled_norm2(p, "sheaf.solver.cg")?;
    if p_norm == 0.0 {
        return Ok(None);
    }
    let p_hat: Vec<f64> = p.iter().map(|&v| v / p_norm).collect();
    let ap_hat = apply_scaled_laplacian(layout, &p_hat, jacobi)?;
    let denom_hat = dot(&p_hat, &ap_hat);
    ensure_finite(denom_hat, "sheaf.solver.cg")?;
    if denom_hat <= CG_BREAKDOWN_RATIO {
        return Ok(None);
    }
    let alpha_p_hat = (r_norm / denom_hat) * (r_norm / p_norm);
    ensure_finite(alpha_p_hat, "sheaf.solver.cg")?;
    for i in 0..x.len() {
        if jacobi.active[i] {
            let next_x = x[i] + (alpha_p_hat * p_hat[i]) / jacobi.col_norms[i];
            ensure_finite(next_x, "sheaf.solver.cg")?;
            x[i] = next_x;
            r[i] -= alpha_p_hat * ap_hat[i];
            ensure_finite(r[i], "sheaf.solver.cg")?;
        }
    }
    let r_new_norm = scaled_norm2(r, "sheaf.solver.cg")?;
    let ratio = r_new_norm / r_norm;
    let beta = ratio * ratio;
    ensure_finite(beta, "sheaf.solver.cg")?;
    for (pi, &ri) in p.iter_mut().zip(r.iter()) {
        *pi = ri + beta * *pi;
        ensure_finite(*pi, "sheaf.solver.cg")?;
    }
    Ok(Some(r_new_norm))
}

fn run_conjugate_gradient(
    layout: &SheafLayout<'_>,
    x: &mut [f64],
    jacobi: &JacobiScaling,
    config: &SheafDiffusionConfig,
) -> Result<SolverOutcome> {
    let (mut r, _, e0_norm) = scaled_residual(layout, x, jacobi)?;
    let mut r_norm = scaled_norm2(&r, "sheaf.scaled_residual")?;
    let ref_scale = r_norm.max(e0_norm);
    let mut p = r.clone();
    let mut iters = 0usize;
    let mut breakdown = false;
    while relative_residual(r_norm, ref_scale) > config.tolerance && iters < config.max_iterations {
        match cg_step(layout, x, &mut r, &mut p, r_norm, jacobi)? {
            Some(next_norm) => {
                r_norm = next_norm;
                iters += 1;
            }
            None => {
                breakdown = true;
                break;
            }
        }
    }
    let status = if relative_residual(r_norm, ref_scale) <= config.tolerance {
        SheafSolveStatus::Converged
    } else if breakdown {
        SheafSolveStatus::NumericalBreakdown
    } else {
        SheafSolveStatus::MaxIterationsReached
    };
    finalize_outcome(layout, x, jacobi, ref_scale, status, iters, None)
}

fn build_obstruction(
    space_id: &Id,
    dirichlet_energy: f64,
    eps: f64,
    witnesses: &[EdgeDisagreementWitness],
) -> Result<Obstruction> {
    let prov = Provenance::new(
        SourceRef::new(SourceKind::custom("sheaf_diffusion")?)
            .with_uri("higher-graphen://sheaf-diffusion")?,
        Confidence::new(1.0)?,
    );
    let threshold = 1e-15 * dirichlet_energy;
    let active: Vec<&EdgeDisagreementWitness> = witnesses
        .iter()
        .filter(|w| w.squared_norm > threshold)
        .collect();
    let mut counterexample = Counterexample::new(
        "pinned Dirichlet constraints cannot be harmonized to zero sheaf energy",
    )?
    .with_assignment("dirichlet_energy", format!("{dirichlet_energy:.12e}"))?
    .with_assignment("obstruction_eps", format!("{eps:.12e}"))?;
    let mut obs = Obstruction::new(
        Id::new(format!("obs:sheaf_diffusion:{space_id}"))?,
        space_id.clone(),
        ObstructionType::FailedGluing,
        ObstructionExplanation::new(format!(
            "pinned sheaf harmonic extension retains Dirichlet energy {dirichlet_energy:.6e} > {eps:.6e} across {} conflicting edge(s)",
            active.len()
        ))?,
        Severity::High,
        prov,
    );
    for witness in &active {
        obs = obs.with_location_cell(witness.edge_id.clone());
        counterexample = counterexample.with_path_cell(witness.edge_id.clone());
    }
    if let Some(top) = active.first() {
        counterexample = counterexample
            .with_assignment("top_edge_id", top.edge_id.to_string())?
            .with_assignment("top_edge_norm", format!("{:.12e}", top.norm))?;
    }
    Ok(obs.with_counterexample(counterexample))
}

/// Runs real-valued sheaf diffusion or Dirichlet harmonic extension on a cellular sheaf.
pub fn solve_sheaf_diffusion(input: &SheafDiffusionInput) -> Result<SheafDiffusionReport> {
    validate_sheaf(&input.sheaf)?;
    validate_config(&input.config)?;
    validate_assignment_map(
        &input.sheaf,
        &input.initial_assignment,
        "sheaf.initial_assignment",
        false,
    )?;
    validate_assignment_map(
        &input.sheaf,
        &input.dirichlet_pins,
        "sheaf.dirichlet_pins",
        false,
    )?;
    let layout = build_layout(&input.sheaf)?;
    let (mut x, pinned) = pack_state(&layout, &input.initial_assignment, &input.dirichlet_pins);
    let jacobi = compute_jacobi_scaling(&layout, &pinned)?;
    let outcome = match input.config.solver {
        SheafSolverKind::DampedDiffusion => {
            run_damped_diffusion(&layout, &mut x, &jacobi, &input.config)?
        }
        SheafSolverKind::ConjugateGradient => {
            run_conjugate_gradient(&layout, &mut x, &jacobi, &input.config)?
        }
    };
    let (dirichlet_energy, edge_disagreements) = evaluate_energy_packed(&layout, &x)?;
    let has_pins = !input.dirichlet_pins.is_empty();
    let certified = outcome.status == SheafSolveStatus::Converged
        && outcome.relative_residual_norm <= input.config.tolerance.min(CERTIFICATION_TOL_CAP);
    let mut obstructions = Vec::new();
    if has_pins && certified && dirichlet_energy > input.config.obstruction_eps {
        obstructions.push(build_obstruction(
            &input.sheaf.space_id,
            dirichlet_energy,
            input.config.obstruction_eps,
            &edge_disagreements,
        )?);
    }
    Ok(SheafDiffusionReport {
        stalk_values: unpack_state(&layout, &x),
        dirichlet_energy,
        edge_disagreements,
        solver: input.config.solver,
        converged: outcome.status == SheafSolveStatus::Converged,
        status: outcome.status,
        iterations_used: outcome.iterations_used,
        residual_norm: outcome.residual_norm,
        relative_residual_norm: outcome.relative_residual_norm,
        effective_step_size: outcome.effective_step_size,
        has_pins,
        obstructions,
    })
}
