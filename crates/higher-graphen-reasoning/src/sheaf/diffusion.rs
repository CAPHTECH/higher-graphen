//! Real-valued cellular sheaf Laplacian, damped diffusion, and Dirichlet harmonic extension.

use super::diffusion_types::{
    all_pinned_lower_bound, bad_field, bounded_cert_row_count, certify_qr_lower_bound, checked_len,
    checked_vec_bytes, dot, ensure_finite, row_residual_err, scaled_norm2, validate_assignment_map,
    validate_config, validate_sheaf, NormAccum, MAX_CERT_COLS,
};
pub use super::diffusion_types::{
    EdgeDisagreementWitness, RealCellularSheaf, RealEdgeRestriction, RealMatrix,
    RealSheafEnergyReport, SheafDiffusionConfig, SheafDiffusionInput, SheafDiffusionReport,
    SheafLaplacian, SheafSolveStatus, SheafSolverKind,
};
use crate::obstruction::{Counterexample, Obstruction, ObstructionExplanation, ObstructionType};
use higher_graphen_core::{Confidence, Id, Provenance, Result, Severity, SourceKind, SourceRef};
use std::collections::BTreeMap;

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

fn build_layout(sheaf: &RealCellularSheaf) -> Result<SheafLayout<'_>> {
    let mut v_offsets = BTreeMap::new();
    let mut total_dim = 0usize;
    for (vid, &dim) in &sheaf.vertex_stalk_dims {
        let _ = checked_vec_bytes::<f64>(dim, "sheaf.vertex_stalk_dims")?;
        v_offsets.insert(vid.clone(), (total_dim, dim));
        total_dim = total_dim
            .checked_add(dim)
            .ok_or_else(|| bad_field("sheaf.vertex_stalk_dims", "total dimension overflow"))?;
        let _ = checked_vec_bytes::<f64>(total_dim, "sheaf.vertex_stalk_dims")?;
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
) -> Result<(Vec<f64>, Vec<bool>)> {
    let n = checked_vec_bytes::<f64>(layout.total_dim, "sheaf.state")?;
    let mut x = vec![0.0; n];
    let mut pinned_mask = vec![false; n];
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
    Ok((x, pinned_mask))
}

fn unpack_state(layout: &SheafLayout<'_>, x: &[f64]) -> BTreeMap<Id, Vec<f64>> {
    layout
        .v_offsets
        .iter()
        .map(|(vid, &(start, dim))| (vid.clone(), x[start..start + dim].to_vec()))
        .collect()
}

fn add_edge_residual(buf: &mut [f64], mat: &RealMatrix, x_slice: &[f64], sign: f64) -> Result<()> {
    for (r, slot) in buf.iter_mut().enumerate() {
        let val: f64 = mat
            .row_slice_validated(r)
            .iter()
            .zip(x_slice.iter())
            .map(|(&m, &x)| m * x)
            .sum();
        *slot += sign * val;
        ensure_finite(*slot, "sheaf.edge_residual")?;
    }
    Ok(())
}

fn emit_row_slice(
    row: &[f64],
    offset: usize,
    sign: f64,
    f: &mut impl FnMut(usize, f64) -> Result<()>,
) -> Result<()> {
    for (c, &v) in row.iter().enumerate() {
        if v != 0.0 {
            f(offset + c, sign * v)?;
        }
    }
    Ok(())
}

fn visit_edge_row(
    layout: &SheafLayout<'_>,
    r: &RealEdgeRestriction,
    row_idx: usize,
    mut f: impl FnMut(usize, f64) -> Result<()>,
) -> Result<()> {
    let (su, _) = layout.v_offsets[&r.from_vertex];
    let (sv, _) = layout.v_offsets[&r.to_vertex];
    let row_u = r.from_matrix.row_slice_validated(row_idx);
    let row_v = r.to_matrix.row_slice_validated(row_idx);
    if r.from_vertex == r.to_vertex {
        for (c, (&vu, &vv)) in row_u.iter().zip(row_v.iter()).enumerate() {
            let val = vu - vv;
            ensure_finite(val, "sheaf.coboundary")?;
            if val != 0.0 {
                f(su + c, val)?;
            }
        }
        return Ok(());
    }
    if su < sv {
        emit_row_slice(row_u, su, 1.0, &mut f)?;
        emit_row_slice(row_v, sv, -1.0, &mut f)
    } else {
        emit_row_slice(row_v, sv, -1.0, &mut f)?;
        emit_row_slice(row_u, su, 1.0, &mut f)
    }
}

fn compute_edge_diff(
    layout: &SheafLayout<'_>,
    r: &RealEdgeRestriction,
    x: &[f64],
) -> Result<Vec<f64>> {
    let (su, du) = layout.v_offsets[&r.from_vertex];
    let (sv, dv) = layout.v_offsets[&r.to_vertex];
    let rows = checked_vec_bytes::<f64>(r.from_matrix.rows, "sheaf.edge_residual")?;
    let mut diff = vec![0.0; rows];
    add_edge_residual(&mut diff, &r.from_matrix, &x[su..su + du], 1.0)?;
    add_edge_residual(&mut diff, &r.to_matrix, &x[sv..sv + dv], -1.0)?;
    Ok(diff)
}

fn scaled_residual_and_edge_norm(
    layout: &SheafLayout<'_>,
    x: &[f64],
    jacobi: &JacobiScaling,
) -> Result<(Vec<f64>, f64, f64)> {
    let mut r_scaled = vec![0.0; layout.total_dim];
    let mut r_unscaled = vec![0.0; layout.total_dim];
    let mut edge_norms = Vec::with_capacity(layout.ordered_edges.len());
    for r in &layout.ordered_edges {
        let diff = compute_edge_diff(layout, r, x)?;
        edge_norms.push(scaled_norm2(&diff, "sheaf.edge_residual")?);
        for (row_idx, &ev) in diff.iter().enumerate() {
            if ev == 0.0 {
                continue;
            }
            visit_edge_row(layout, r, row_idx, |col, val| {
                if jacobi.active[col] {
                    // Divide by column norm BEFORE multiplying by `ev` to prevent underflow (F2).
                    let scaled_entry = val / jacobi.col_norms[col];
                    r_scaled[col] -= scaled_entry * ev;
                    ensure_finite(r_scaled[col], "sheaf.scaled_residual")?;
                    r_unscaled[col] -= val * ev;
                    ensure_finite(r_unscaled[col], "sheaf.residual_norm")?;
                }
                Ok(())
            })?;
        }
    }
    let unscaled_norm = scaled_norm2(&r_unscaled, "sheaf.residual_norm")?;
    let edge_norm = scaled_norm2(&edge_norms, "sheaf.edge_residual")?;
    Ok((r_scaled, unscaled_norm, edge_norm))
}

fn apply_scaled_laplacian(
    layout: &SheafLayout<'_>,
    p_hat: &[f64],
    jacobi: &JacobiScaling,
) -> Result<Vec<f64>> {
    let mut out = vec![0.0; layout.total_dim];
    for r in &layout.ordered_edges {
        for row_idx in 0..r.from_matrix.rows {
            let mut y = 0.0;
            visit_edge_row(layout, r, row_idx, |col, val| {
                if jacobi.active[col] {
                    y += (val / jacobi.col_norms[col]) * p_hat[col];
                }
                Ok(())
            })?;
            ensure_finite(y, "sheaf.solver.scale")?;
            visit_edge_row(layout, r, row_idx, |col, val| {
                if jacobi.active[col] {
                    out[col] += (val / jacobi.col_norms[col]) * y;
                    ensure_finite(out[col], "sheaf.solver.scale")?;
                }
                Ok(())
            })?;
        }
    }
    Ok(out)
}

fn compute_jacobi_scaling(layout: &SheafLayout<'_>, pinned: &[bool]) -> Result<JacobiScaling> {
    let n = layout.total_dim;
    let mut max_abs = vec![0.0_f64; n];
    let mut sum_sq = vec![0.0_f64; n];
    for r in &layout.ordered_edges {
        for row_idx in 0..r.from_matrix.rows {
            visit_edge_row(layout, r, row_idx, |col, val| {
                max_abs[col] = max_abs[col].max(val.abs());
                Ok(())
            })?;
        }
    }
    for r in &layout.ordered_edges {
        for row_idx in 0..r.from_matrix.rows {
            visit_edge_row(layout, r, row_idx, |col, val| {
                if max_abs[col] > 0.0 {
                    let s = val / max_abs[col];
                    sum_sq[col] += s * s;
                }
                Ok(())
            })?;
        }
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
            let mut row_abs_sum = 0.0;
            visit_edge_row(layout, r, row_idx, |col, val| {
                if jacobi.active[col] {
                    row_abs_sum += (val / jacobi.col_norms[col]).abs();
                }
                Ok(())
            })?;
            visit_edge_row(layout, r, row_idx, |col, val| {
                if jacobi.active[col] {
                    row_bounds[col] += (val / jacobi.col_norms[col]).abs() * row_abs_sum;
                    ensure_finite(row_bounds[col], "sheaf.gershgorin_bound")?;
                }
                Ok(())
            })?;
        }
    }
    Ok(row_bounds.into_iter().fold(0.0_f64, f64::max))
}

/// Assembles the dense symmetric positive semi-definite sheaf Laplacian `L_F = δ^T δ`.
pub fn assemble_sheaf_laplacian(sheaf: &RealCellularSheaf) -> Result<SheafLaplacian> {
    validate_sheaf(sheaf)?;
    let layout = build_layout(sheaf)?;
    let n = layout.total_dim;
    let mut data = vec![0.0; checked_len(n, n, "sheaf.laplacian")?];
    for r in &layout.ordered_edges {
        for row_idx in 0..r.from_matrix.rows {
            visit_edge_row(&layout, r, row_idx, |ci, vi| {
                let base = ci * n;
                visit_edge_row(&layout, r, row_idx, |cj, vj| {
                    let prod = vi * vj;
                    ensure_finite(prod, "sheaf.laplacian")?;
                    let sum = data[base + cj] + prod;
                    ensure_finite(sum, "sheaf.laplacian")?;
                    data[base + cj] = sum;
                    Ok(())
                })
            })?;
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
    let (x, _) = pack_state(&layout, assignment, &empty_pins)?;
    let (total_energy, edge_disagreements) = evaluate_energy_packed(&layout, &x)?;
    Ok(RealSheafEnergyReport {
        total_energy,
        edge_disagreements,
    })
}

fn relative_residual(r_scaled_norm: f64, ref_scale: f64) -> f64 {
    if ref_scale == 0.0 {
        0.0
    } else {
        r_scaled_norm / ref_scale
    }
}

struct FinalizeArgs {
    ref_scale: f64,
    tol: f64,
    breakdown: bool,
    iterations_used: usize,
    effective_step_size: Option<f64>,
}

fn finalize_outcome(
    layout: &SheafLayout<'_>,
    x: &[f64],
    jacobi: &JacobiScaling,
    args: FinalizeArgs,
) -> Result<SolverOutcome> {
    let (r_scaled, residual_norm, _) = scaled_residual_and_edge_norm(layout, x, jacobi)?;
    let r_scaled_norm = scaled_norm2(&r_scaled, "sheaf.scaled_residual")?;
    let rel = relative_residual(r_scaled_norm, args.ref_scale);
    ensure_finite(rel, "sheaf.relative_residual_norm")?;
    let status = if rel <= args.tol {
        SheafSolveStatus::Converged
    } else if args.breakdown {
        SheafSolveStatus::NumericalBreakdown
    } else {
        SheafSolveStatus::MaxIterationsReached
    };
    Ok(SolverOutcome {
        status,
        iterations_used: args.iterations_used,
        residual_norm,
        relative_residual_norm: rel,
        effective_step_size: args.effective_step_size,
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
    let (mut r, _, e0_norm) = scaled_residual_and_edge_norm(layout, x, jacobi)?;
    let mut r_norm = scaled_norm2(&r, "sheaf.scaled_residual")?;
    let ref_scale = r_norm.max(e0_norm);
    let mut iters = 0usize;
    while relative_residual(r_norm, ref_scale) > config.tolerance && iters < config.max_iterations {
        for i in 0..x.len() {
            if jacobi.active[i] {
                let next = x[i] + (step * r[i]) / jacobi.col_norms[i];
                ensure_finite(next, "sheaf.config.step_size")?;
                x[i] = next;
            }
        }
        (r, _, _) = scaled_residual_and_edge_norm(layout, x, jacobi)?;
        r_norm = scaled_norm2(&r, "sheaf.scaled_residual")?;
        iters += 1;
    }
    finalize_outcome(
        layout,
        x,
        jacobi,
        FinalizeArgs {
            ref_scale,
            tol: config.tolerance,
            breakdown: false,
            iterations_used: iters,
            effective_step_size: Some(step),
        },
    )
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
    let (mut r, _, e0_norm) = scaled_residual_and_edge_norm(layout, x, jacobi)?;
    let mut r_norm = scaled_norm2(&r, "sheaf.scaled_residual")?;
    let ref_scale = r_norm.max(e0_norm);
    let mut p = r.clone();
    let mut iters = 0usize;
    let mut breakdown = false;
    while iters < config.max_iterations {
        if relative_residual(r_norm, ref_scale) <= config.tolerance {
            (r, _, _) = scaled_residual_and_edge_norm(layout, x, jacobi)?;
            r_norm = scaled_norm2(&r, "sheaf.scaled_residual")?;
            if relative_residual(r_norm, ref_scale) <= config.tolerance {
                break;
            }
            p = r.clone();
        }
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
    finalize_outcome(
        layout,
        x,
        jacobi,
        FinalizeArgs {
            ref_scale,
            tol: config.tolerance,
            breakdown,
            iterations_used: iters,
            effective_step_size: None,
        },
    )
}

fn build_qr_system(
    layout: &SheafLayout<'_>,
    x: &[f64],
    jacobi: &JacobiScaling,
    active_cols: &[usize],
    k: usize,
) -> Result<(Vec<Vec<f64>>, Vec<f64>)> {
    let col_pos: BTreeMap<usize, usize> = active_cols
        .iter()
        .enumerate()
        .map(|(p, &c)| (c, p))
        .collect();
    let mut cols = vec![vec![0.0; k]; active_cols.len()];
    let mut rhs = Vec::with_capacity(k);
    let mut row_cursor = 0usize;
    for r in &layout.ordered_edges {
        let diff = compute_edge_diff(layout, r, x)?;
        for (ri, &ev) in diff.iter().enumerate() {
            rhs.push(ev);
            visit_edge_row(layout, r, ri, |col, val| {
                if let Some(&pos) = col_pos.get(&col) {
                    cols[pos][row_cursor] = val / jacobi.col_norms[col];
                }
                Ok(())
            })?;
            row_cursor += 1;
        }
    }
    Ok((cols, rhs))
}

fn all_pinned_residual_stats(
    layout: &SheafLayout<'_>,
    x: &[f64],
) -> Result<Option<(f64, f64, usize)>> {
    let mut r_accum = NormAccum::new();
    let mut d_accum = NormAccum::new();
    let mut total_rows = 0usize;
    for r in &layout.ordered_edges {
        let diff = compute_edge_diff(layout, r, x)?;
        let (su, du) = layout.v_offsets[&r.from_vertex];
        let (sv, dv) = layout.v_offsets[&r.to_vertex];
        let (xu, xv) = (&x[su..su + du], &x[sv..sv + dv]);
        for (row_idx, &ev) in diff.iter().enumerate() {
            let Some(next) = total_rows.checked_add(1) else {
                return Ok(None);
            };
            total_rows = next;
            r_accum.push(ev);
            let row_u = r.from_matrix.row_slice_validated(row_idx);
            let row_v = r.to_matrix.row_slice_validated(row_idx);
            let Some(err) = row_residual_err(row_u, xu, row_v, xv) else {
                return Ok(None);
            };
            d_accum.push(err);
        }
    }
    Ok(match (r_accum.finish(), d_accum.finish()) {
        (Some(rn), Some(dn)) => Some((rn, dn, total_rows)),
        _ => None,
    })
}

fn certified_energy_lower_bound(
    layout: &SheafLayout<'_>,
    x: &[f64],
    jacobi: &JacobiScaling,
) -> Result<Option<f64>> {
    let mut active_cols = Vec::new();
    for (i, &is_active) in jacobi.active.iter().enumerate() {
        if is_active {
            if active_cols.len() >= MAX_CERT_COLS {
                return Ok(None);
            }
            active_cols.push(i);
        }
    }
    let m = active_cols.len();
    if m == 0 {
        let Some((r_norm, delta_norm, total_rows)) = all_pinned_residual_stats(layout, x)? else {
            return Ok(None);
        };
        return Ok(all_pinned_lower_bound(r_norm, delta_norm, total_rows));
    }
    let Some(k) = bounded_cert_row_count(layout.ordered_edges.iter().map(|r| r.from_matrix.rows))
    else {
        return Ok(None);
    };
    let Some((_, delta_norm, _)) = all_pinned_residual_stats(layout, x)? else {
        return Ok(None);
    };
    let (cols, rhs) = build_qr_system(layout, x, jacobi, &active_cols, k)?;
    certify_qr_lower_bound(cols, rhs, m, k, delta_norm)
}

fn build_obstruction(
    space_id: &Id,
    dirichlet_energy: f64,
    lower_bound: f64,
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
    .with_assignment("certified_lower_bound", format!("{lower_bound:.12e}"))?
    .with_assignment("obstruction_eps", format!("{eps:.12e}"))?;
    let mut obs = Obstruction::new(
        Id::new(format!("obs:sheaf_diffusion:{space_id}"))?,
        space_id.clone(),
        ObstructionType::FailedGluing,
        ObstructionExplanation::new(format!(
            "pinned sheaf harmonic extension has certified minimum Dirichlet energy >= {lower_bound:.6e} > {eps:.6e} across {} conflicting edge(s)",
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
    let (mut x, pinned) = pack_state(&layout, &input.initial_assignment, &input.dirichlet_pins)?;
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
    let certified_energy_lower_bound =
        if has_pins && dirichlet_energy > input.config.obstruction_eps {
            certified_energy_lower_bound(&layout, &x, &jacobi)?
        } else {
            None
        };
    let mut obstructions = Vec::new();
    if outcome.status == SheafSolveStatus::Converged {
        if let Some(lb) = certified_energy_lower_bound {
            if lb > input.config.obstruction_eps {
                obstructions.push(build_obstruction(
                    &input.sheaf.space_id,
                    dirichlet_energy,
                    lb,
                    input.config.obstruction_eps,
                    &edge_disagreements,
                )?);
            }
        }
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
        certified_energy_lower_bound,
        obstructions,
    })
}
