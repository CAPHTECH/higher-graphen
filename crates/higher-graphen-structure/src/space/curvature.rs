//! Discrete Ricci curvature over finite 2-complexes and [`crate::space::SpaceReader`] graphs.
//!
//! Provides:
//! - [`forman_ricci_curvature`]: Forman's combinatorial Ricci curvature (Theorem 2.2)
//!   on unweighted or positively weighted graphs and 2-complexes, reusing
//!   [`OrientedEdge`] and [`OrientedFace`] from `space::spectral_hodge`.
//! - [`ollivier_ricci_curvature`]: Ollivier-Ricci curvature with configurable laziness
//!   `alpha` in `[0, 1)` over shortest-path metric, reusing `topology::transport`.

use super::{OrientedEdge, OrientedFace};
use higher_graphen_core::{CoreError, Id, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[path = "curvature_ollivier.rs"]
mod ollivier;

pub use ollivier::ollivier_ricci_curvature;

/// Default absolute cutoff used to classify negative bottlenecks (`< -tol`)
/// and positive community cores (`> tol`) in curvature witness lists.
pub const DEFAULT_WITNESS_TOLERANCE: f64 = 1e-9;

/// Input parameters for Forman-Ricci curvature on a finite weighted or unweighted 2-complex.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FormanRicciInput {
    /// Ordered unique 0-cell identifiers.
    pub cell_ids_0: Vec<Id>,
    /// Ordered oriented 1-cells with unique edge identifiers.
    pub edges_1: Vec<OrientedEdge>,
    /// Optional ordered oriented 2-cells (triangles or higher polygons).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub faces_2: Vec<OrientedFace>,
    /// Optional strictly positive finite vertex weights; defaults to `1.0` each when empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub vertex_weights: Vec<f64>,
    /// Optional strictly positive finite edge weights; defaults to `1.0` each when empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub edge_weights: Vec<f64>,
    /// Optional strictly positive finite face weights; defaults to `1.0` each when empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub face_weights: Vec<f64>,
    /// Maximum number of witnesses returned in each sorted witness list.
    pub max_witnesses: usize,
}

impl FormanRicciInput {
    /// Creates an unweighted Forman-Ricci input with default witness limit `10`.
    #[must_use]
    pub fn new(
        cell_ids_0: Vec<Id>,
        edges_1: Vec<OrientedEdge>,
        faces_2: Vec<OrientedFace>,
    ) -> Self {
        Self {
            cell_ids_0,
            edges_1,
            faces_2,
            vertex_weights: Vec::new(),
            edge_weights: Vec::new(),
            face_weights: Vec::new(),
            max_witnesses: 10,
        }
    }

    /// Sets explicit positive finite weights for vertices, edges, and faces.
    #[must_use]
    pub fn with_weights(
        mut self,
        vertex_weights: Vec<f64>,
        edge_weights: Vec<f64>,
        face_weights: Vec<f64>,
    ) -> Self {
        self.vertex_weights = vertex_weights;
        self.edge_weights = edge_weights;
        self.face_weights = face_weights;
        self
    }

    /// Sets the maximum number of witnesses per list.
    #[must_use]
    pub fn with_max_witnesses(mut self, max_witnesses: usize) -> Self {
        self.max_witnesses = max_witnesses;
        self
    }
}

/// Input parameters for Ollivier-Ricci curvature over a [`crate::space::SpaceReader`] graph.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OllivierRicciInput {
    /// Owning space identifier.
    pub space_id: Id,
    /// Optional allowed relation types; empty allows all relation types.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub relation_types: Vec<String>,
    /// Lazy random-walk self-stay probability in `[0.0, 1.0)`.
    pub alpha: f64,
    /// Strictly positive finite Sinkhorn entropic regularization parameter.
    pub epsilon: f64,
    /// Maximum Sinkhorn iterations per edge (`>= 1`).
    pub max_iter: usize,
    /// Non-negative finite Sinkhorn marginal conservation tolerance.
    pub tolerance: f64,
    /// Maximum number of witnesses returned in each sorted witness list.
    pub max_witnesses: usize,
}

impl OllivierRicciInput {
    /// Creates an Ollivier-Ricci input with safe defaults (`alpha = 0.5`).
    #[must_use]
    pub fn new(space_id: Id) -> Self {
        Self {
            space_id,
            relation_types: Vec::new(),
            alpha: 0.5,
            epsilon: 0.1,
            max_iter: 2000,
            tolerance: 1e-7,
            max_witnesses: 10,
        }
    }

    /// Sets allowed relation types.
    #[must_use]
    pub fn with_relation_types(mut self, relation_types: impl IntoIterator<Item = String>) -> Self {
        let set: BTreeSet<String> = relation_types.into_iter().collect();
        self.relation_types = set.into_iter().collect();
        self
    }

    /// Sets laziness parameter `alpha` in `[0.0, 1.0)`.
    #[must_use]
    pub fn with_alpha(mut self, alpha: f64) -> Self {
        self.alpha = alpha;
        self
    }

    /// Sets Sinkhorn regularization, iteration cap, and tolerance.
    #[must_use]
    pub fn with_sinkhorn_params(mut self, epsilon: f64, max_iter: usize, tolerance: f64) -> Self {
        self.epsilon = epsilon;
        self.max_iter = max_iter;
        self.tolerance = tolerance;
        self
    }

    /// Sets maximum witnesses returned in each sorted witness list.
    #[must_use]
    pub fn with_max_witnesses(mut self, max_witnesses: usize) -> Self {
        self.max_witnesses = max_witnesses;
        self
    }
}

/// Edge curvature witness for bottleneck or community-core reporting.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CurvatureEdgeWitness {
    /// Edge cell identifier.
    pub edge_id: Id,
    /// Tail endpoint cell identifier.
    pub from_cell_id: Id,
    /// Head endpoint cell identifier.
    pub to_cell_id: Id,
    /// Discrete Ricci curvature on this edge.
    pub curvature: f64,
}

/// Deterministic Forman-Ricci curvature report for a finite 2-complex.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FormanRicciReport {
    /// Per-edge Forman-Ricci curvature keyed deterministically by edge identifier.
    pub edge_curvatures: BTreeMap<Id, f64>,
    /// Per-vertex mean incident Forman-Ricci curvature (`0.0` for isolated vertices).
    pub vertex_curvatures: BTreeMap<Id, f64>,
    /// Mean curvature across all edges (`0.0` when there are no edges).
    pub mean_curvature: f64,
    /// Minimum curvature across all edges (`0.0` when there are no edges).
    pub min_curvature: f64,
    /// Maximum curvature across all edges (`0.0` when there are no edges).
    pub max_curvature: f64,
    /// Most negative-curvature edges (`curvature < -DEFAULT_WITNESS_TOLERANCE`)
    /// sorted ascending by curvature, then `edge_id`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub negative_bottlenecks: Vec<CurvatureEdgeWitness>,
    /// Most positive-curvature edges (`curvature > DEFAULT_WITNESS_TOLERANCE`)
    /// sorted descending by curvature, then `edge_id`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub positive_cores: Vec<CurvatureEdgeWitness>,
}

/// Deterministic Ollivier-Ricci curvature report over a [`crate::space::SpaceReader`] graph.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OllivierRicciReport {
    /// Owning space identifier.
    pub space_id: Id,
    /// Laziness parameter used for lazy random walks.
    pub alpha: f64,
    /// Sinkhorn entropic regularization parameter used for W1 transport.
    pub epsilon: f64,
    /// Per-edge Ollivier-Ricci curvature keyed deterministically by edge identifier.
    pub edge_curvatures: BTreeMap<Id, f64>,
    /// Per-vertex mean incident Ollivier-Ricci curvature (`0.0` for isolated vertices).
    pub vertex_curvatures: BTreeMap<Id, f64>,
    /// Mean curvature across all evaluated edges (`0.0` when there are no edges).
    pub mean_curvature: f64,
    /// Minimum curvature across all evaluated edges (`0.0` when there are no edges).
    pub min_curvature: f64,
    /// Maximum curvature across all evaluated edges (`0.0` when there are no edges).
    pub max_curvature: f64,
    /// Maximum Sinkhorn marginal conservation error across all edges.
    pub max_marginal_error: f64,
    /// True when every edge Sinkhorn solve converged within tolerance.
    pub all_converged: bool,
    /// Most negative-curvature edges (`curvature < -DEFAULT_WITNESS_TOLERANCE`)
    /// sorted ascending by curvature, then `edge_id`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub negative_bottlenecks: Vec<CurvatureEdgeWitness>,
    /// Most positive-curvature edges (`curvature > DEFAULT_WITNESS_TOLERANCE`)
    /// sorted descending by curvature, then `edge_id`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub positive_cores: Vec<CurvatureEdgeWitness>,
}

fn bad_field(field: &str, reason: impl Into<String>) -> CoreError {
    CoreError::MalformedField {
        field: field.to_owned(),
        reason: reason.into(),
    }
}

fn resolve_positive_weights(field: &str, raw: &[f64], expected_len: usize) -> Result<Vec<f64>> {
    if raw.is_empty() {
        return Ok(vec![1.0; expected_len]);
    }
    if raw.len() != expected_len {
        return Err(bad_field(
            field,
            "weight vector length must match cell count",
        ));
    }
    for &w in raw {
        if !w.is_finite() || w <= 0.0 {
            return Err(bad_field(
                field,
                "all weights must be strictly positive and finite",
            ));
        }
    }
    Ok(raw.to_vec())
}

fn ensure_unique_ids(field: &str, ids: impl Iterator<Item = Id>) -> Result<()> {
    let mut seen = BTreeSet::new();
    for id in ids {
        if !seen.insert(id.clone()) {
            return Err(bad_field(field, format!("duplicate identifier {id}")));
        }
    }
    Ok(())
}

fn validate_edges(edges: &[OrientedEdge], nv: usize) -> Result<()> {
    ensure_unique_ids("curvature.edges_1", edges.iter().map(|e| e.edge_id.clone()))?;
    for edge in edges {
        if edge.from_idx >= nv || edge.to_idx >= nv {
            return Err(bad_field(
                "curvature.edges_1",
                "edge vertex index out of bounds",
            ));
        }
        if edge.from_idx == edge.to_idx {
            return Err(bad_field(
                "curvature.edges_1",
                "self-loops are not supported",
            ));
        }
    }
    Ok(())
}

fn ensure_finite(field: &str, value: f64) -> Result<f64> {
    if value.is_finite() {
        Ok(value)
    } else {
        Err(bad_field(
            field,
            "numeric range overflow produced non-finite curvature value",
        ))
    }
}

fn verify_boundary_polygon(vertex_adj: &BTreeMap<usize, Vec<usize>>) -> Result<()> {
    if vertex_adj.values().any(|nbrs| nbrs.len() != 2) {
        return Err(bad_field(
            "curvature.faces_2",
            "face boundary must be a simple polygon (every vertex must have degree 2)",
        ));
    }
    let Some(&start) = vertex_adj.keys().next() else {
        return Ok(());
    };
    let mut visited = BTreeSet::new();
    let mut stack = vec![start];
    while let Some(v) = stack.pop() {
        if !visited.insert(v) {
            continue;
        }
        if let Some(nbrs) = vertex_adj.get(&v) {
            for &n in nbrs {
                if !visited.contains(&n) {
                    stack.push(n);
                }
            }
        }
    }
    if visited.len() != vertex_adj.len() {
        return Err(bad_field(
            "curvature.faces_2",
            "face boundary must be connected (single simple polygon)",
        ));
    }
    Ok(())
}

fn validate_face_boundary(face: &OrientedFace, edges: &[OrientedEdge]) -> Result<()> {
    if face.boundary_edges.len() < 3 {
        return Err(bad_field(
            "curvature.faces_2",
            "face boundary must contain at least 3 edges",
        ));
    }
    let mut seen = BTreeSet::new();
    let mut net_incidence: BTreeMap<usize, i64> = BTreeMap::new();
    let mut vertex_adj: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for &(ei, sign) in &face.boundary_edges {
        if ei >= edges.len() || (sign != 1 && sign != -1) {
            return Err(bad_field(
                "curvature.faces_2",
                "face boundary edge out of bounds or invalid sign",
            ));
        }
        if !seen.insert(ei) {
            return Err(bad_field(
                "curvature.faces_2",
                "face boundary contains duplicate edge index",
            ));
        }
        let s = i64::from(sign);
        let u = edges[ei].from_idx;
        let v = edges[ei].to_idx;
        *net_incidence.entry(u).or_insert(0) -= s;
        *net_incidence.entry(v).or_insert(0) += s;
        vertex_adj.entry(u).or_default().push(v);
        vertex_adj.entry(v).or_default().push(u);
    }
    if net_incidence.values().any(|&v| v != 0) {
        return Err(bad_field(
            "curvature.faces_2",
            "face boundary is not closed (B_1 * B_2 != 0)",
        ));
    }
    verify_boundary_polygon(&vertex_adj)
}

fn validate_faces(faces: &[OrientedFace], edges: &[OrientedEdge]) -> Result<()> {
    ensure_unique_ids("curvature.faces_2", faces.iter().map(|f| f.face_id.clone()))?;
    for face in faces {
        validate_face_boundary(face, edges)?;
    }
    Ok(())
}

fn build_incidence_tables(
    nv: usize,
    ne: usize,
    edges: &[OrientedEdge],
    faces: &[OrientedFace],
) -> (Vec<Vec<usize>>, Vec<Vec<usize>>) {
    let mut vertex_edges = vec![Vec::new(); nv];
    for (ei, edge) in edges.iter().enumerate() {
        vertex_edges[edge.from_idx].push(ei);
        vertex_edges[edge.to_idx].push(ei);
    }
    let mut edge_faces = vec![Vec::new(); ne];
    for (fi, face) in faces.iter().enumerate() {
        for &(ei, _) in &face.boundary_edges {
            edge_faces[ei].push(fi);
        }
    }
    (vertex_edges, edge_faces)
}

struct FormanComplex<'a> {
    edges: &'a [OrientedEdge],
    faces: &'a [OrientedFace],
    vertex_edges: Vec<Vec<usize>>,
    edge_faces: Vec<Vec<usize>>,
    v_weights: Vec<f64>,
    e_weights: Vec<f64>,
    f_weights: Vec<f64>,
}

impl<'a> FormanComplex<'a> {
    fn new(
        nv: usize,
        edges: &'a [OrientedEdge],
        faces: &'a [OrientedFace],
        v_weights: Vec<f64>,
        e_weights: Vec<f64>,
        f_weights: Vec<f64>,
    ) -> Self {
        let (vertex_edges, edge_faces) = build_incidence_tables(nv, edges.len(), edges, faces);
        Self {
            edges,
            faces,
            vertex_edges,
            edge_faces,
            v_weights,
            e_weights,
            f_weights,
        }
    }

    fn accumulate_parallel_terms(&self, ei: usize, sum: &mut ExactSum) -> Result<()> {
        let edge = &self.edges[ei];
        let mut shared_vertices: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for &v in &[edge.from_idx, edge.to_idx] {
            for &other in &self.vertex_edges[v] {
                if other != ei {
                    shared_vertices.entry(other).or_default().push(v);
                }
            }
        }
        let mut shared_faces: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for &fi in &self.edge_faces[ei] {
            for &(other, _) in &self.faces[fi].boundary_edges {
                if other != ei {
                    shared_faces.entry(other).or_default().push(fi);
                }
            }
        }
        let w_e = self.e_weights[ei];
        for (&other, verts) in &shared_vertices {
            if !shared_faces.contains_key(&other) {
                let w_other = self.e_weights[other];
                for &v in verts {
                    add_vertex_parallel_terms(sum, self.v_weights[v], w_e, w_other)?;
                }
            }
        }
        for (&other, face_indices) in &shared_faces {
            if !shared_vertices.contains_key(&other) {
                let w_other = self.e_weights[other];
                for &fi in face_indices {
                    add_face_parallel_terms(sum, w_e, w_other, self.f_weights[fi])?;
                }
            }
        }
        Ok(())
    }

    fn edge_curvature(&self, ei: usize) -> Result<f64> {
        let edge = &self.edges[ei];
        let w_e = self.e_weights[ei];
        let mut sum = ExactSum::default();
        for &fi in &self.edge_faces[ei] {
            sum.add(exact_coface_term(w_e, self.f_weights[fi])?)?;
        }
        sum.add(self.v_weights[edge.from_idx])?;
        sum.add(self.v_weights[edge.to_idx])?;
        self.accumulate_parallel_terms(ei, &mut sum)?;
        sum.finish()
    }
}

/// Exact Shewchuk grow-expansion accumulator preserving cancellation across wide scales.
#[derive(Default)]
struct ExactSum {
    partials: Vec<f64>,
}

impl ExactSum {
    fn add(&mut self, mut x: f64) -> Result<()> {
        ensure_finite("curvature.numeric_range", x)?;
        if x == 0.0 {
            return Ok(());
        }
        let mut next = Vec::with_capacity(self.partials.len() + 1);
        for &y in &self.partials {
            let mut y = y;
            if x.abs() < y.abs() {
                std::mem::swap(&mut x, &mut y);
            }
            let (hi, lo) = two_sum(x, y);
            if !hi.is_finite() || !lo.is_finite() {
                return Err(bad_field(
                    "curvature.numeric_range",
                    "numeric range overflow produced non-finite curvature value",
                ));
            }
            if lo != 0.0 {
                next.push(lo);
            }
            x = hi;
        }
        if x != 0.0 {
            next.push(x);
        }
        self.partials = next;
        Ok(())
    }

    fn finish(self) -> Result<f64> {
        let mut total = 0.0f64;
        for p in self.partials.into_iter().rev() {
            total = ensure_finite("curvature.numeric_range", total + p)?;
        }
        Ok(total)
    }
}

fn two_sum(a: f64, b: f64) -> (f64, f64) {
    let s = a + b;
    let b_virt = s - a;
    let a_virt = s - b_virt;
    let b_round = b - b_virt;
    let a_round = a - a_virt;
    (s, a_round + b_round)
}

fn positive_power_term(field: &str, log_value: f64) -> Result<f64> {
    ensure_finite(field, log_value)?;
    ensure_finite(field, log_value.exp())
}

fn exact_coface_term(w_e: f64, w_f: f64) -> Result<f64> {
    if w_e == w_f {
        return Ok(w_e);
    }
    let ratio = w_e / w_f;
    let direct = ratio * w_e;
    if ratio.is_normal() && direct.is_normal() {
        return Ok(direct);
    }
    positive_power_term("curvature.numeric_range", 2.0 * w_e.ln() - w_f.ln())
}

fn is_sterbenz_pair(a: f64, b: f64) -> bool {
    a >= 0.5 * b && b >= 0.5 * a
}

/// Computes `sqrt(num / den) - 1 = t / (1 + sqrt(1 + t))` with `t = (num - den) / den`
/// for near-equal Sterbenz pairs so exact subnormal differences and extreme scales
/// (`2^-1022` and `2^1023`) preserve precision inside `ExactSum`.
fn near_equal_sqrt_ratio_delta(num: f64, den: f64) -> Option<f64> {
    if !is_sterbenz_pair(num, den) {
        return None;
    }
    let diff = num - den;
    let t = diff / den;
    if !t.is_finite() || t <= -1.0 {
        return None;
    }
    let s = (1.0 + t).sqrt();
    let denom = 1.0 + s;
    let delta = t / denom;
    (s.is_normal() && denom.is_normal() && delta.is_finite()).then_some(delta)
}

fn add_vertex_parallel_terms(sum: &mut ExactSum, v_w: f64, w_e: f64, w_other: f64) -> Result<()> {
    if w_e == w_other {
        return sum.add(-v_w);
    }
    if let Some(delta_ratio) = near_equal_sqrt_ratio_delta(w_e, w_other) {
        let delta = v_w * delta_ratio;
        if delta.is_finite() && delta != 0.0 {
            sum.add(-v_w)?;
            return sum.add(-delta);
        }
    }
    let se = w_e.sqrt();
    let so = w_other.sqrt();
    let ratio = se / so;
    let direct = v_w * ratio;
    if se.is_normal() && so.is_normal() && ratio.is_normal() && direct.is_normal() {
        return sum.add(-direct);
    }
    let term = positive_power_term(
        "curvature.numeric_range",
        v_w.ln() + 0.5 * w_e.ln() - 0.5 * w_other.ln(),
    )?;
    sum.add(-term)
}

fn add_face_parallel_terms(sum: &mut ExactSum, w_e: f64, w_other: f64, w_f: f64) -> Result<()> {
    if w_e == w_other {
        return sum.add(-exact_coface_term(w_e, w_f)?);
    }
    if let Some(delta_ratio) = near_equal_sqrt_ratio_delta(w_other, w_e) {
        let base = exact_coface_term(w_e, w_f)?;
        let delta = base * delta_ratio;
        if base.is_normal() && delta.is_finite() && delta != 0.0 {
            sum.add(-base)?;
            return sum.add(-delta);
        }
    }
    let ratio = w_e / w_f;
    let se = w_e.sqrt();
    let so = w_other.sqrt();
    let left = ratio * se;
    let direct = left * so;
    if ratio.is_normal()
        && se.is_normal()
        && so.is_normal()
        && left.is_normal()
        && direct.is_normal()
    {
        return sum.add(-direct);
    }
    let term = positive_power_term(
        "curvature.numeric_range",
        1.5 * w_e.ln() + 0.5 * w_other.ln() - w_f.ln(),
    )?;
    sum.add(-term)
}

pub(super) fn build_witness_lists(
    witnesses: &[CurvatureEdgeWitness],
    max_witnesses: usize,
) -> (Vec<CurvatureEdgeWitness>, Vec<CurvatureEdgeWitness>) {
    let mut negative: Vec<CurvatureEdgeWitness> = witnesses
        .iter()
        .filter(|w| w.curvature < -DEFAULT_WITNESS_TOLERANCE)
        .cloned()
        .collect();
    negative.sort_by(|a, b| {
        a.curvature
            .total_cmp(&b.curvature)
            .then_with(|| a.edge_id.cmp(&b.edge_id))
    });
    negative.truncate(max_witnesses);

    let mut positive: Vec<CurvatureEdgeWitness> = witnesses
        .iter()
        .filter(|w| w.curvature > DEFAULT_WITNESS_TOLERANCE)
        .cloned()
        .collect();
    positive.sort_by(|a, b| {
        b.curvature
            .total_cmp(&a.curvature)
            .then_with(|| a.edge_id.cmp(&b.edge_id))
    });
    positive.truncate(max_witnesses);
    (negative, positive)
}

fn summarize_curvatures(values: &[f64]) -> Result<(f64, f64, f64)> {
    if values.is_empty() {
        return Ok((0.0, 0.0, 0.0));
    }
    let count = values.len() as f64;
    let mut mean = 0.0f64;
    let mut min_v = f64::INFINITY;
    let mut max_v = f64::NEG_INFINITY;
    for &v in values {
        ensure_finite("curvature.numeric_range", v)?;
        mean = ensure_finite("curvature.numeric_range", mean + v / count)?;
        min_v = min_v.min(v);
        max_v = max_v.max(v);
    }
    Ok((
        mean,
        ensure_finite("curvature.numeric_range", min_v)?,
        ensure_finite("curvature.numeric_range", max_v)?,
    ))
}

fn aggregate_vertex_curvatures(
    cell_ids: &[Id],
    witnesses: &[CurvatureEdgeWitness],
) -> Result<BTreeMap<Id, f64>> {
    let mut counts: BTreeMap<Id, usize> = cell_ids.iter().map(|id| (id.clone(), 0)).collect();
    for w in witnesses {
        if let Some(c) = counts.get_mut(&w.from_cell_id) {
            *c += 1;
        }
        if let Some(c) = counts.get_mut(&w.to_cell_id) {
            *c += 1;
        }
    }
    let mut means: BTreeMap<Id, f64> = cell_ids.iter().map(|id| (id.clone(), 0.0)).collect();
    for w in witnesses {
        let cf = counts.get(&w.from_cell_id).copied().unwrap_or(1) as f64;
        if let Some(entry) = means.get_mut(&w.from_cell_id) {
            *entry = ensure_finite("curvature.numeric_range", *entry + w.curvature / cf)?;
        }
        let ct = counts.get(&w.to_cell_id).copied().unwrap_or(1) as f64;
        if let Some(entry) = means.get_mut(&w.to_cell_id) {
            *entry = ensure_finite("curvature.numeric_range", *entry + w.curvature / ct)?;
        }
    }
    Ok(means)
}

/// Computes Forman-Ricci curvature on a finite unweighted or positively weighted
/// graph or 2-complex (Forman 2003, Theorem 2.2).
///
/// Parallel-edge and coface product-ratios are evaluated in log-magnitude space
/// to prevent intermediate overflow/underflow across mixed weight scales.
/// Witness lists use [`DEFAULT_WITNESS_TOLERANCE`] (`1e-9`) as their cutoff.
pub fn forman_ricci_curvature(input: &FormanRicciInput) -> Result<FormanRicciReport> {
    ensure_unique_ids("curvature.cell_ids_0", input.cell_ids_0.iter().cloned())?;
    validate_edges(&input.edges_1, input.cell_ids_0.len())?;
    validate_faces(&input.faces_2, &input.edges_1)?;
    let v_weights = resolve_positive_weights(
        "curvature.vertex_weights",
        &input.vertex_weights,
        input.cell_ids_0.len(),
    )?;
    let e_weights = resolve_positive_weights(
        "curvature.edge_weights",
        &input.edge_weights,
        input.edges_1.len(),
    )?;
    let f_weights = resolve_positive_weights(
        "curvature.face_weights",
        &input.face_weights,
        input.faces_2.len(),
    )?;
    let complex = FormanComplex::new(
        input.cell_ids_0.len(),
        &input.edges_1,
        &input.faces_2,
        v_weights,
        e_weights,
        f_weights,
    );
    let mut edge_curvatures = BTreeMap::new();
    let mut witnesses = Vec::with_capacity(input.edges_1.len());
    let mut values = Vec::with_capacity(input.edges_1.len());
    for (ei, edge) in input.edges_1.iter().enumerate() {
        let k = complex.edge_curvature(ei)?;
        edge_curvatures.insert(edge.edge_id.clone(), k);
        witnesses.push(CurvatureEdgeWitness {
            edge_id: edge.edge_id.clone(),
            from_cell_id: input.cell_ids_0[edge.from_idx].clone(),
            to_cell_id: input.cell_ids_0[edge.to_idx].clone(),
            curvature: k,
        });
        values.push(k);
    }
    let vertex_curvatures = aggregate_vertex_curvatures(&input.cell_ids_0, &witnesses)?;
    let (mean_curvature, min_curvature, max_curvature) = summarize_curvatures(&values)?;
    let (negative_bottlenecks, positive_cores) =
        build_witness_lists(&witnesses, input.max_witnesses);
    Ok(FormanRicciReport {
        edge_curvatures,
        vertex_curvatures,
        mean_curvature,
        min_curvature,
        max_curvature,
        negative_bottlenecks,
        positive_cores,
    })
}
