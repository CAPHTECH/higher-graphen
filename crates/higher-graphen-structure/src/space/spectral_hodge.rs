//! Discrete Hodge decomposition on finite 2-complexes (`C^1 = grad ⊕ curl ⊕ harmonic`).

use higher_graphen_core::{CoreError, Id, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Oriented 1-cell (`edge_id: from_vertex -> to_vertex`).
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OrientedEdge {
    /// Edge cell identifier.
    pub edge_id: Id,
    /// Tail vertex index in `cell_ids_0`.
    pub from_idx: usize,
    /// Head vertex index in `cell_ids_0`.
    pub to_idx: usize,
}

/// Oriented 2-cell represented as signed boundary edge indices `(edge_idx, sign ∈ {-1, +1})`.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OrientedFace {
    /// Face cell identifier.
    pub face_id: Id,
    /// Boundary edges with orientation signs (`+1` or `-1`).
    pub boundary_edges: Vec<(usize, i8)>,
}

/// Input parameters for discrete Hodge 1-chain decomposition.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HodgeDecompositionInput {
    /// Ordered 0-cell identifiers.
    pub cell_ids_0: Vec<Id>,
    /// Ordered oriented 1-cells.
    pub edges_1: Vec<OrientedEdge>,
    /// Ordered oriented 2-cells (triangles or higher polygons).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub faces_2: Vec<OrientedFace>,
    /// Edge flow vector aligned with `edges_1`.
    pub edge_flow: Vec<f64>,
    /// Maximum Conjugate Gradient iterations for normal equations.
    pub max_iterations: usize,
    /// Residual tolerance for Conjugate Gradient solves.
    pub tolerance: f64,
}

/// Top curl edge witness sorted by descending `|curl_flow|`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CurlEdgeWitness {
    /// Edge cell identifier.
    pub edge_id: Id,
    /// Curl component value on this edge.
    pub curl_value: f64,
}

/// Output report for discrete Hodge 1-chain decomposition.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HodgeDecompositionReport {
    /// Exact acyclic gradient component (`g = B_1^T φ`).
    pub gradient_flow: Vec<f64>,
    /// Local rotational curl component (`c = B_2 ψ`).
    pub curl_flow: Vec<f64>,
    /// Global harmonic component (`h = f - g - c`).
    pub harmonic_flow: Vec<f64>,
    /// Squared L2 energy of gradient flow.
    pub gradient_energy: f64,
    /// Squared L2 energy of curl flow.
    pub curl_energy: f64,
    /// Squared L2 energy of harmonic flow.
    pub harmonic_energy: f64,
    /// Fraction of total flow energy in gradient component.
    pub gradient_ratio: f64,
    /// Fraction of total flow energy in curl component.
    pub curl_ratio: f64,
    /// Fraction of total flow energy in harmonic component.
    pub harmonic_ratio: f64,
    /// Edges carrying largest absolute curl flow (top 10).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub top_curl_edges: Vec<CurlEdgeWitness>,
    /// Total CG iterations executed across gradient and curl solves.
    pub iterations_used: usize,
    /// Maximum normal-equation residual norm.
    pub residual: f64,
}

fn bad_field(field: &str, reason: &str) -> CoreError {
    CoreError::MalformedField {
        field: field.to_owned(),
        reason: reason.to_owned(),
    }
}

fn validate_hodge_input(input: &HodgeDecompositionInput) -> Result<()> {
    if input.edge_flow.len() != input.edges_1.len() {
        return Err(bad_field(
            "hodge.edge_flow",
            "edge_flow length must equal edges_1 length",
        ));
    }
    let nv = input.cell_ids_0.len();
    for edge in &input.edges_1 {
        if edge.from_idx >= nv || edge.to_idx >= nv {
            return Err(bad_field(
                "hodge.edges_1",
                "edge vertex index out of bounds",
            ));
        }
    }
    let ne = input.edges_1.len();
    for face in &input.faces_2 {
        for &(ei, sign) in &face.boundary_edges {
            if ei >= ne || (sign != 1 && sign != -1) {
                return Err(bad_field(
                    "hodge.faces_2",
                    "face boundary edge out of bounds or invalid sign",
                ));
            }
        }
    }
    Ok(())
}

fn apply_b1(nv: usize, edges: &[OrientedEdge], flow: &[f64]) -> Vec<f64> {
    let mut div = vec![0.0; nv];
    for (ei, edge) in edges.iter().enumerate() {
        div[edge.to_idx] += flow[ei];
        div[edge.from_idx] -= flow[ei];
    }
    div
}

fn apply_b1_t(edges: &[OrientedEdge], phi: &[f64]) -> Vec<f64> {
    edges
        .iter()
        .map(|e| phi[e.to_idx] - phi[e.from_idx])
        .collect()
}

fn apply_b2(ne: usize, faces: &[OrientedFace], psi: &[f64]) -> Vec<f64> {
    let mut out = vec![0.0; ne];
    for (fi, face) in faces.iter().enumerate() {
        for &(ei, sign) in &face.boundary_edges {
            out[ei] += (sign as f64) * psi[fi];
        }
    }
    out
}

fn apply_b2_t(faces: &[OrientedFace], flow: &[f64]) -> Vec<f64> {
    faces
        .iter()
        .map(|face| {
            face.boundary_edges
                .iter()
                .map(|&(ei, sign)| (sign as f64) * flow[ei])
                .sum()
        })
        .collect()
}

fn dot(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b.iter()).map(|(x, y)| x * y).sum()
}

fn solve_cg_op<F>(
    n: usize,
    rhs: &[f64],
    max_iters: usize,
    tol: f64,
    op: F,
) -> (Vec<f64>, usize, f64)
where
    F: Fn(&[f64]) -> Vec<f64>,
{
    let mut x = vec![0.0; n];
    let mut r = rhs.to_vec();
    let mut p = r.clone();
    let mut rs_old = dot(&r, &r);
    let mut iters = 0usize;
    for _ in 0..max_iters {
        if rs_old.sqrt() <= tol {
            break;
        }
        let ap = op(&p);
        let denom = dot(&p, &ap);
        if denom.abs() <= 1e-18 {
            break;
        }
        let alpha = rs_old / denom;
        for i in 0..n {
            x[i] += alpha * p[i];
            r[i] -= alpha * ap[i];
        }
        let rs_new = dot(&r, &r);
        let beta = rs_new / rs_old;
        for i in 0..n {
            p[i] = r[i] + beta * p[i];
        }
        rs_old = rs_new;
        iters += 1;
    }
    (x, iters, rs_old.sqrt())
}

fn top_curl_witnesses(edges: &[OrientedEdge], curl: &[f64]) -> Vec<CurlEdgeWitness> {
    let mut by_edge: BTreeMap<Id, f64> = BTreeMap::new();
    for (ei, edge) in edges.iter().enumerate() {
        let val = curl[ei];
        if val.abs() > 1e-12 {
            by_edge.insert(edge.edge_id.clone(), val);
        }
    }
    let mut list: Vec<CurlEdgeWitness> = by_edge
        .into_iter()
        .map(|(edge_id, curl_value)| CurlEdgeWitness {
            edge_id,
            curl_value,
        })
        .collect();
    list.sort_by(|a, b| {
        b.curl_value
            .abs()
            .total_cmp(&a.curl_value.abs())
            .then_with(|| a.edge_id.cmp(&b.edge_id))
    });
    list.truncate(10);
    list
}

/// Decomposes a 1-chain edge flow into orthogonal gradient, curl, and harmonic components:
/// `f = B_1^T φ + B_2 ψ + h`.
pub fn hodge_decompose_1_chains(
    input: &HodgeDecompositionInput,
) -> Result<HodgeDecompositionReport> {
    validate_hodge_input(input)?;
    let nv = input.cell_ids_0.len();
    let ne = input.edges_1.len();
    let nf = input.faces_2.len();
    let rhs_grad = apply_b1(nv, &input.edges_1, &input.edge_flow);
    let (phi, it_g, res_g) =
        solve_cg_op(nv, &rhs_grad, input.max_iterations, input.tolerance, |v| {
            let mut y = apply_b1(nv, &input.edges_1, &apply_b1_t(&input.edges_1, v));
            for (yi, &vi) in y.iter_mut().zip(v.iter()) {
                *yi += 1e-9 * vi;
            }
            y
        });
    let gradient_flow = apply_b1_t(&input.edges_1, &phi);
    let residual_after_grad: Vec<f64> = input
        .edge_flow
        .iter()
        .zip(gradient_flow.iter())
        .map(|(f, g)| f - g)
        .collect();
    let (curl_flow, it_c, res_c) = if nf == 0 {
        (vec![0.0; ne], 0usize, 0.0)
    } else {
        let rhs_curl = apply_b2_t(&input.faces_2, &residual_after_grad);
        let (psi, it, res) =
            solve_cg_op(nf, &rhs_curl, input.max_iterations, input.tolerance, |v| {
                let mut y = apply_b2_t(&input.faces_2, &apply_b2(ne, &input.faces_2, v));
                for (yi, &vi) in y.iter_mut().zip(v.iter()) {
                    *yi += 1e-9 * vi;
                }
                y
            });
        (apply_b2(ne, &input.faces_2, &psi), it, res)
    };
    let harmonic_flow: Vec<f64> = residual_after_grad
        .iter()
        .zip(curl_flow.iter())
        .map(|(r, c)| r - c)
        .collect();
    let gradient_energy = dot(&gradient_flow, &gradient_flow);
    let curl_energy = dot(&curl_flow, &curl_flow);
    let harmonic_energy = dot(&harmonic_flow, &harmonic_flow);
    let total = dot(&input.edge_flow, &input.edge_flow).max(1e-18);
    Ok(HodgeDecompositionReport {
        top_curl_edges: top_curl_witnesses(&input.edges_1, &curl_flow),
        gradient_flow,
        curl_flow,
        harmonic_flow,
        gradient_energy,
        curl_energy,
        harmonic_energy,
        gradient_ratio: gradient_energy / total,
        curl_ratio: curl_energy / total,
        harmonic_ratio: harmonic_energy / total,
        iterations_used: it_g + it_c,
        residual: res_g.max(res_c),
    })
}
