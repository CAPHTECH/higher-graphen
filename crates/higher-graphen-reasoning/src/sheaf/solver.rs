//! Exact `F_2` coboundary RREF cohomology solver and sheaf Dirichlet energy evaluator.

use crate::obstruction::{Obstruction, ObstructionExplanation, ObstructionType};
use higher_graphen_core::{CoreError, Id, Provenance, Result, Severity, SourceKind, SourceRef};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Restriction maps `ρ_{u→e}` and `ρ_{v→e}` attached to a single edge.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EdgeRestriction {
    /// Edge identifier.
    pub edge_id: Id,
    /// Tail vertex identifier.
    pub from_vertex: Id,
    /// Head vertex identifier.
    pub to_vertex: Id,
    /// Matrix mapping `from_vertex` stalk to `edge_id` stalk (`rows = dim(E), cols = dim(V_u)`).
    pub from_matrix: Vec<Vec<u8>>,
    /// Matrix mapping `to_vertex` stalk to `edge_id` stalk (`rows = dim(E), cols = dim(V_v)`).
    pub to_matrix: Vec<Vec<u8>>,
}

/// Finite cellular sheaf over a 1-complex.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CellularSheaf {
    /// Owning space identifier.
    pub space_id: Id,
    /// Stalk dimension at each vertex.
    pub vertex_stalk_dims: BTreeMap<Id, usize>,
    /// Stalk dimension at each edge.
    pub edge_stalk_dims: BTreeMap<Id, usize>,
    /// Edge restriction maps.
    pub restrictions: Vec<EdgeRestriction>,
}

/// Exact `F_2` cellular sheaf cohomology report.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SheafCohomologyReport {
    /// Dimension of global sections `H^0 = ker(δ^0)`.
    pub h0_dimension: usize,
    /// Dimension of global consistency obstructions `H^1 = coker(δ^0)`.
    pub h1_dimension: usize,
    /// Basis vectors for global sections `H^0` (bounded to first 8 vectors).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub h0_basis: Vec<BTreeMap<Id, Vec<u8>>>,
    /// Edges participating in non-trivial `H^1` cokernel rows.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub inconsistent_edge_witnesses: Vec<Id>,
    /// Minimal frustrated edge cycles detected when `H^1 > 0`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub minimal_frustrated_cycles: Vec<Vec<Id>>,
    /// Structured obstructions emitted when global consistency cannot be glued.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub obstructions: Vec<Obstruction>,
}

/// Continuous sheaf Dirichlet energy report `E(x) = ∑ ||ρ_{u→e} x_u - ρ_{v→e} x_v||²`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SheafEnergyReport {
    /// Total Dirichlet disagreement energy.
    pub total_energy: f64,
    /// Per-edge squared disagreement norms.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub edge_disagreements: BTreeMap<Id, f64>,
}

fn bad_field(field: &str, reason: &str) -> CoreError {
    CoreError::MalformedField {
        field: field.to_owned(),
        reason: reason.to_owned(),
    }
}

fn validate_sheaf(sheaf: &CellularSheaf) -> Result<()> {
    for r in &sheaf.restrictions {
        let Some(&du) = sheaf.vertex_stalk_dims.get(&r.from_vertex) else {
            return Err(bad_field("sheaf.from_vertex", "missing vertex stalk dim"));
        };
        let Some(&dv) = sheaf.vertex_stalk_dims.get(&r.to_vertex) else {
            return Err(bad_field("sheaf.to_vertex", "missing vertex stalk dim"));
        };
        let Some(&de) = sheaf.edge_stalk_dims.get(&r.edge_id) else {
            return Err(bad_field("sheaf.edge_id", "missing edge stalk dim"));
        };
        if r.from_matrix.len() != de || r.to_matrix.len() != de {
            return Err(bad_field(
                "sheaf.restriction",
                "row count must match edge stalk dim",
            ));
        }
        if r.from_matrix.iter().any(|row| row.len() != du)
            || r.to_matrix.iter().any(|row| row.len() != dv)
        {
            return Err(bad_field(
                "sheaf.restriction",
                "column count must match vertex stalk dim",
            ));
        }
    }
    Ok(())
}

type OffsetMap = BTreeMap<Id, (usize, usize)>;
type CoboundaryBuild = (Vec<Vec<u8>>, OffsetMap, OffsetMap, usize, usize);

fn build_coboundary_f2(sheaf: &CellularSheaf) -> CoboundaryBuild {
    let mut v_offsets = BTreeMap::new();
    let mut cols = 0usize;
    for (v, &dim) in &sheaf.vertex_stalk_dims {
        v_offsets.insert(v.clone(), (cols, dim));
        cols += dim;
    }
    let mut e_offsets = BTreeMap::new();
    let mut rows = 0usize;
    for r in &sheaf.restrictions {
        let dim = sheaf.edge_stalk_dims[&r.edge_id];
        e_offsets.insert(r.edge_id.clone(), (rows, dim));
        rows += dim;
    }
    let mut mat = vec![vec![0u8; cols]; rows];
    for r in &sheaf.restrictions {
        let (r0, de) = e_offsets[&r.edge_id];
        let (cu, du) = v_offsets[&r.from_vertex];
        let (cv, dv) = v_offsets[&r.to_vertex];
        for i in 0..de {
            for j in 0..du {
                mat[r0 + i][cu + j] ^= r.from_matrix[i][j] & 1;
            }
            for j in 0..dv {
                mat[r0 + i][cv + j] ^= r.to_matrix[i][j] & 1;
            }
        }
    }
    (mat, v_offsets, e_offsets, rows, cols)
}

fn rref_f2(mat: &mut [Vec<u8>], cols: usize) -> (Vec<usize>, Vec<bool>) {
    let rows = mat.len();
    let mut pivot_cols = Vec::new();
    let mut row_is_pivot = vec![false; rows];
    let mut r = 0usize;
    for c in 0..cols {
        let Some(piv) = (r..rows).find(|&i| mat[i][c] == 1) else {
            continue;
        };
        mat.swap(r, piv);
        for i in 0..rows {
            if i != r && mat[i][c] == 1 {
                let row_r = mat[r].clone();
                for (a, b) in mat[i].iter_mut().zip(row_r.iter()) {
                    *a ^= *b;
                }
            }
        }
        pivot_cols.push(c);
        row_is_pivot[r] = true;
        r += 1;
        if r == rows {
            break;
        }
    }
    (pivot_cols, row_is_pivot)
}

fn extract_kernel_basis(
    rref: &[Vec<u8>],
    pivot_cols: &[usize],
    cols: usize,
    v_offsets: &BTreeMap<Id, (usize, usize)>,
) -> Vec<BTreeMap<Id, Vec<u8>>> {
    let piv_set: BTreeSet<usize> = pivot_cols.iter().copied().collect();
    let free_cols: Vec<usize> = (0..cols).filter(|c| !piv_set.contains(c)).take(8).collect();
    let mut basis = Vec::new();
    for fc in free_cols {
        let mut vec_x = vec![0u8; cols];
        vec_x[fc] = 1;
        for (row_idx, &pc) in pivot_cols.iter().enumerate() {
            vec_x[pc] = rref[row_idx][fc];
        }
        let mut section = BTreeMap::new();
        for (vid, &(start, dim)) in v_offsets {
            section.insert(vid.clone(), vec_x[start..start + dim].to_vec());
        }
        basis.push(section);
    }
    basis
}

fn find_frustrated_edges(
    sheaf: &CellularSheaf,
    e_offsets: &BTreeMap<Id, (usize, usize)>,
    rows: usize,
    cols: usize,
    mat: &[Vec<u8>],
) -> (Vec<Id>, Vec<Vec<Id>>) {
    // Transpose mat to compute coker(δ^0) = ker((δ^0)^T): non-zero coordinates are inconsistent edges.
    let mut mat_t = vec![vec![0u8; rows]; cols];
    for (r, row) in mat.iter().enumerate() {
        for (c, &val) in row.iter().enumerate() {
            mat_t[c][r] = val;
        }
    }
    let (piv_t, _) = rref_f2(&mut mat_t, rows);
    let piv_set: BTreeSet<usize> = piv_t.into_iter().collect();
    let free_rows: Vec<usize> = (0..rows).filter(|r| !piv_set.contains(r)).take(8).collect();
    let mut edge_set = BTreeSet::new();
    let mut cycles = Vec::new();
    for fr in free_rows {
        let mut cok = vec![0u8; rows];
        cok[fr] = 1;
        for (idx, &pc) in piv_t_sorted(&piv_set).iter().enumerate() {
            if idx < mat_t.len() {
                cok[pc] = mat_t[idx][fr];
            }
        }
        let mut cyc = Vec::new();
        for (eid, &(start, dim)) in e_offsets {
            if (start..start + dim).any(|r| cok[r] == 1) {
                edge_set.insert(eid.clone());
                cyc.push(eid.clone());
            }
        }
        if !cyc.is_empty() && !cycles.contains(&cyc) {
            cycles.push(cyc);
        }
    }
    let _ = sheaf;
    (edge_set.into_iter().collect(), cycles)
}

fn piv_t_sorted(piv_set: &BTreeSet<usize>) -> Vec<usize> {
    piv_set.iter().copied().collect()
}

/// Computes exact `F_2` cellular sheaf cohomology `H^0` and `H^1`, returning structured
/// obstructions for frustrated consistency loops when `H^1 > 0`.
pub fn analyze_sheaf_cohomology(sheaf: &CellularSheaf) -> Result<SheafCohomologyReport> {
    validate_sheaf(sheaf)?;
    let (orig_mat, v_offsets, e_offsets, rows, cols) = build_coboundary_f2(sheaf);
    let mut mat = orig_mat.clone();
    let (pivot_cols, _) = rref_f2(&mut mat, cols);
    let rank = pivot_cols.len();
    let h0_dimension = cols.saturating_sub(rank);
    let h1_dimension = rows.saturating_sub(rank);
    let h0_basis = extract_kernel_basis(&mat, &pivot_cols, cols, &v_offsets);
    let (inconsistent_edge_witnesses, minimal_frustrated_cycles) = if h1_dimension > 0 {
        find_frustrated_edges(sheaf, &e_offsets, rows, cols, &orig_mat)
    } else {
        (Vec::new(), Vec::new())
    };
    let mut obstructions = Vec::new();
    if h1_dimension > 0 {
        let obs_id = Id::new(format!("obs:sheaf_h1:{}", sheaf.space_id))?;
        let prov = Provenance::new(
            SourceRef::new(SourceKind::custom("sheaf")?).with_uri("higher-graphen://sheaf")?,
            higher_graphen_core::Confidence::new(1.0)?,
        );
        let mut obs = Obstruction::new(
            obs_id,
            sheaf.space_id.clone(),
            ObstructionType::custom("sheaf_h1_inconsistency")?,
            ObstructionExplanation::new(format!(
                "cellular sheaf has H^1 dimension {h1_dimension} across {} witness edges",
                inconsistent_edge_witnesses.len()
            ))?,
            Severity::Medium,
            prov,
        );
        for eid in &inconsistent_edge_witnesses {
            obs = obs.with_location_cell(eid.clone());
        }
        obstructions.push(obs);
    }
    Ok(SheafCohomologyReport {
        h0_dimension,
        h1_dimension,
        h0_basis,
        inconsistent_edge_witnesses,
        minimal_frustrated_cycles,
        obstructions,
    })
}

/// Evaluates continuous sheaf Dirichlet energy `E(x) = ∑ ||ρ_{u→e} x_u - ρ_{v→e} x_v||_2^2`.
pub fn evaluate_sheaf_laplacian_energy(
    sheaf: &CellularSheaf,
    assignment: &BTreeMap<Id, Vec<f64>>,
) -> Result<SheafEnergyReport> {
    validate_sheaf(sheaf)?;
    let mut total = 0.0;
    let mut per_edge = BTreeMap::new();
    for r in &sheaf.restrictions {
        let xu = assignment
            .get(&r.from_vertex)
            .ok_or_else(|| bad_field("sheaf.assignment", "missing from_vertex assignment"))?;
        let xv = assignment
            .get(&r.to_vertex)
            .ok_or_else(|| bad_field("sheaf.assignment", "missing to_vertex assignment"))?;
        let mut edge_e = 0.0;
        for (row_u, row_v) in r.from_matrix.iter().zip(r.to_matrix.iter()) {
            let lu: f64 = row_u
                .iter()
                .zip(xu.iter())
                .map(|(&m, &x)| (m as f64) * x)
                .sum();
            let lv: f64 = row_v
                .iter()
                .zip(xv.iter())
                .map(|(&m, &x)| (m as f64) * x)
                .sum();
            let diff = lu - lv;
            edge_e += diff * diff;
        }
        per_edge.insert(r.edge_id.clone(), edge_e);
        total += edge_e;
    }
    Ok(SheafEnergyReport {
        total_energy: total,
        edge_disagreements: per_edge,
    })
}
