//! Real-valued cellular sheaf Laplacian, damped diffusion, and Dirichlet harmonic extension.

use super::diffusion_types::{bad_field, checked_len, dot, ensure_finite};
pub use super::diffusion_types::{
    EdgeDisagreementWitness, RealCellularSheaf, RealEdgeRestriction, RealMatrix,
    RealSheafEnergyReport, SheafDiffusionConfig, SheafDiffusionInput, SheafDiffusionReport,
    SheafLaplacian, SheafSolverKind,
};
use crate::obstruction::{Counterexample, Obstruction, ObstructionExplanation, ObstructionType};
use higher_graphen_core::{Confidence, Id, Provenance, Result, Severity, SourceKind, SourceRef};
use std::collections::{BTreeMap, BTreeSet};

struct SheafLayout<'a> {
    v_offsets: BTreeMap<Id, (usize, usize)>,
    total_dim: usize,
    ordered_edges: Vec<&'a RealEdgeRestriction>,
}

struct SolverOutcome {
    converged: bool,
    iterations_used: usize,
    residual_norm: f64,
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

fn build_layout(sheaf: &RealCellularSheaf) -> SheafLayout<'_> {
    let mut v_offsets = BTreeMap::new();
    let mut total_dim = 0usize;
    for (vid, &dim) in &sheaf.vertex_stalk_dims {
        v_offsets.insert(vid.clone(), (total_dim, dim));
        total_dim += dim;
    }
    let mut by_edge: BTreeMap<&Id, &RealEdgeRestriction> = BTreeMap::new();
    for r in &sheaf.restrictions {
        by_edge.insert(&r.edge_id, r);
    }
    SheafLayout {
        v_offsets,
        total_dim,
        ordered_edges: by_edge.into_values().collect(),
    }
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

fn add_edge_residual(buf: &mut [f64], mat: &RealMatrix, x_slice: &[f64], sign: f64) {
    for (r, slot) in buf.iter_mut().enumerate() {
        let row = &mat.data[r * mat.cols..(r + 1) * mat.cols];
        let val: f64 = row.iter().zip(x_slice.iter()).map(|(&m, &x)| m * x).sum();
        *slot += sign * val;
    }
}

fn add_transpose_action(out_slice: &mut [f64], mat: &RealMatrix, edge_vec: &[f64], sign: f64) {
    for (r, &ev) in edge_vec.iter().enumerate() {
        let row = &mat.data[r * mat.cols..(r + 1) * mat.cols];
        let scaled = sign * ev;
        for (dst, &m) in out_slice.iter_mut().zip(row.iter()) {
            *dst += scaled * m;
        }
    }
}

fn apply_laplacian(layout: &SheafLayout<'_>, x: &[f64]) -> Vec<f64> {
    let mut lx = vec![0.0; layout.total_dim];
    for r in &layout.ordered_edges {
        let (su, du) = layout.v_offsets[&r.from_vertex];
        let (sv, dv) = layout.v_offsets[&r.to_vertex];
        let mut diff = vec![0.0; r.from_matrix.rows];
        add_edge_residual(&mut diff, &r.from_matrix, &x[su..su + du], 1.0);
        add_edge_residual(&mut diff, &r.to_matrix, &x[sv..sv + dv], -1.0);
        add_transpose_action(&mut lx[su..su + du], &r.from_matrix, &diff, 1.0);
        add_transpose_action(&mut lx[sv..sv + dv], &r.to_matrix, &diff, -1.0);
    }
    lx
}

fn add_outer_row(mat: &mut [f64], n: usize, row_entries: &[(usize, f64)]) {
    for &(ci, vi) in row_entries {
        let base = ci * n;
        for &(cj, vj) in row_entries {
            mat[base + cj] += vi * vj;
        }
    }
}

fn assemble_laplacian_raw(layout: &SheafLayout<'_>) -> Result<RealMatrix> {
    let n = layout.total_dim;
    let mut data = vec![0.0; checked_len(n, n, "sheaf.laplacian")?];
    for r in &layout.ordered_edges {
        let (su, du) = layout.v_offsets[&r.from_vertex];
        let (sv, dv) = layout.v_offsets[&r.to_vertex];
        for row_idx in 0..r.from_matrix.rows {
            let mut entries = Vec::with_capacity(du + dv);
            push_matrix_row(&mut entries, &r.from_matrix, row_idx, su, 1.0);
            push_matrix_row(&mut entries, &r.to_matrix, row_idx, sv, -1.0);
            add_outer_row(&mut data, n, &entries);
        }
    }
    Ok(RealMatrix {
        rows: n,
        cols: n,
        data,
    })
}

fn push_matrix_row(
    entries: &mut Vec<(usize, f64)>,
    mat: &RealMatrix,
    row_idx: usize,
    offset: usize,
    sign: f64,
) {
    for c in 0..mat.cols {
        let v = mat.get(row_idx, c);
        if v != 0.0 {
            entries.push((offset + c, sign * v));
        }
    }
}

/// Assembles the dense symmetric positive semi-definite sheaf Laplacian `L_F = δ^T δ`.
pub fn assemble_sheaf_laplacian(sheaf: &RealCellularSheaf) -> Result<SheafLaplacian> {
    validate_sheaf(sheaf)?;
    let layout = build_layout(sheaf);
    let matrix = assemble_laplacian_raw(&layout)?;
    Ok(SheafLaplacian {
        vertex_offsets: layout.v_offsets,
        matrix,
    })
}

fn evaluate_energy_packed(
    layout: &SheafLayout<'_>,
    x: &[f64],
) -> (f64, Vec<EdgeDisagreementWitness>) {
    let mut total_energy = 0.0;
    let mut witnesses = Vec::with_capacity(layout.ordered_edges.len());
    for r in &layout.ordered_edges {
        let (su, du) = layout.v_offsets[&r.from_vertex];
        let (sv, dv) = layout.v_offsets[&r.to_vertex];
        let mut diff = vec![0.0; r.from_matrix.rows];
        add_edge_residual(&mut diff, &r.from_matrix, &x[su..su + du], 1.0);
        add_edge_residual(&mut diff, &r.to_matrix, &x[sv..sv + dv], -1.0);
        let squared_norm = dot(&diff, &diff);
        total_energy += squared_norm;
        witnesses.push(EdgeDisagreementWitness {
            edge_id: r.edge_id.clone(),
            from_vertex: r.from_vertex.clone(),
            to_vertex: r.to_vertex.clone(),
            norm: squared_norm.sqrt(),
            squared_norm,
        });
    }
    witnesses.sort_by(|a, b| {
        b.norm
            .total_cmp(&a.norm)
            .then_with(|| a.edge_id.cmp(&b.edge_id))
    });
    (total_energy, witnesses)
}

/// Evaluates the continuous sheaf Dirichlet energy and sorted edge disagreement witnesses.
pub fn evaluate_real_sheaf_energy(
    sheaf: &RealCellularSheaf,
    assignment: &BTreeMap<Id, Vec<f64>>,
) -> Result<RealSheafEnergyReport> {
    validate_sheaf(sheaf)?;
    validate_assignment_map(sheaf, assignment, "sheaf.assignment", true)?;
    let layout = build_layout(sheaf);
    let empty_pins = BTreeMap::new();
    let (x, _) = pack_state(&layout, assignment, &empty_pins);
    let (total_energy, edge_disagreements) = evaluate_energy_packed(&layout, &x);
    Ok(RealSheafEnergyReport {
        total_energy,
        edge_disagreements,
    })
}

fn free_residual(layout: &SheafLayout<'_>, x: &[f64], pinned: &[bool]) -> Vec<f64> {
    let lx = apply_laplacian(layout, x);
    lx.into_iter()
        .zip(pinned.iter())
        .map(|(val, &is_pin)| if is_pin { 0.0 } else { -val })
        .collect()
}

fn gershgorin_free_bound(layout: &SheafLayout<'_>, pinned: &[bool]) -> Result<f64> {
    let lap = assemble_laplacian_raw(layout)?;
    let n = lap.rows;
    let mut max_sum = 0.0_f64;
    for (i, &is_pin) in pinned.iter().enumerate() {
        if is_pin {
            continue;
        }
        let row = &lap.data[i * n..(i + 1) * n];
        let row_sum: f64 = row
            .iter()
            .zip(pinned.iter())
            .filter(|(_, &pj)| !pj)
            .map(|(&val, _)| val.abs())
            .sum();
        if row_sum > max_sum {
            max_sum = row_sum;
        }
    }
    Ok(max_sum)
}

fn run_damped_diffusion(
    layout: &SheafLayout<'_>,
    x: &mut [f64],
    pinned: &[bool],
    config: &SheafDiffusionConfig,
) -> Result<SolverOutcome> {
    let step = match config.step_size {
        Some(s) => s,
        None => {
            let bound = gershgorin_free_bound(layout, pinned)?;
            if bound == 0.0 {
                0.0
            } else {
                config.damping / bound
            }
        }
    };
    let mut r = free_residual(layout, x, pinned);
    let mut res_norm = dot(&r, &r).sqrt();
    let mut iters = 0usize;
    while res_norm > config.tolerance && iters < config.max_iterations {
        for i in 0..x.len() {
            if !pinned[i] {
                x[i] += step * r[i];
            }
        }
        if x.iter().any(|v| !v.is_finite()) {
            return Err(bad_field(
                "sheaf.config.step_size",
                "diffusion diverged with non-finite stalk values",
            ));
        }
        r = free_residual(layout, x, pinned);
        res_norm = dot(&r, &r).sqrt();
        iters += 1;
    }
    Ok(SolverOutcome {
        converged: res_norm <= config.tolerance,
        iterations_used: iters,
        residual_norm: res_norm,
        effective_step_size: Some(step),
    })
}

fn apply_masked_laplacian(layout: &SheafLayout<'_>, p: &[f64], pinned: &[bool]) -> Vec<f64> {
    let mut ap = apply_laplacian(layout, p);
    for (val, &is_pin) in ap.iter_mut().zip(pinned.iter()) {
        if is_pin {
            *val = 0.0;
        }
    }
    ap
}

fn run_conjugate_gradient(
    layout: &SheafLayout<'_>,
    x: &mut [f64],
    pinned: &[bool],
    config: &SheafDiffusionConfig,
) -> Result<SolverOutcome> {
    let mut r = free_residual(layout, x, pinned);
    let mut p = r.clone();
    let mut rs_old = dot(&r, &r);
    let mut iters = 0usize;
    while rs_old.sqrt() > config.tolerance && iters < config.max_iterations {
        let ap = apply_masked_laplacian(layout, &p, pinned);
        let denom = dot(&p, &ap);
        let p_norm_sq = dot(&p, &p);
        if denom <= 0.0 || denom <= 1e-30 * p_norm_sq {
            break;
        }
        let alpha = rs_old / denom;
        update_cg_state(x, &mut r, &p, &ap, alpha);
        let rs_new = dot(&r, &r);
        let beta = if rs_old > 0.0 { rs_new / rs_old } else { 0.0 };
        update_cg_direction(&mut p, &r, beta);
        rs_old = rs_new;
        iters += 1;
    }
    let true_r = free_residual(layout, x, pinned);
    let res_norm = dot(&true_r, &true_r).sqrt();
    if x.iter().any(|v| !v.is_finite()) {
        return Err(bad_field(
            "sheaf.solver",
            "conjugate gradient produced non-finite stalk values",
        ));
    }
    Ok(SolverOutcome {
        converged: res_norm <= config.tolerance,
        iterations_used: iters,
        residual_norm: res_norm,
        effective_step_size: None,
    })
}

fn update_cg_state(x: &mut [f64], r: &mut [f64], p: &[f64], ap: &[f64], alpha: f64) {
    for i in 0..x.len() {
        x[i] += alpha * p[i];
        r[i] -= alpha * ap[i];
    }
}

fn update_cg_direction(p: &mut [f64], r: &[f64], beta: f64) {
    for (pi, &ri) in p.iter_mut().zip(r.iter()) {
        *pi = ri + beta * *pi;
    }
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
    let layout = build_layout(&input.sheaf);
    let (mut x, pinned) = pack_state(&layout, &input.initial_assignment, &input.dirichlet_pins);
    let outcome = match input.config.solver {
        SheafSolverKind::DampedDiffusion => {
            run_damped_diffusion(&layout, &mut x, &pinned, &input.config)?
        }
        SheafSolverKind::ConjugateGradient => {
            run_conjugate_gradient(&layout, &mut x, &pinned, &input.config)?
        }
    };
    let (dirichlet_energy, edge_disagreements) = evaluate_energy_packed(&layout, &x);
    let has_pins = !input.dirichlet_pins.is_empty();
    let mut obstructions = Vec::new();
    if has_pins && outcome.converged && dirichlet_energy > input.config.obstruction_eps {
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
        converged: outcome.converged,
        iterations_used: outcome.iterations_used,
        residual_norm: outcome.residual_norm,
        effective_step_size: outcome.effective_step_size,
        has_pins,
        obstructions,
    })
}
