//! Discrete Ricci curvature over finite 2-complexes and [`SpaceReader`] graphs.
//!
//! Provides:
//! - [`forman_ricci_curvature`]: Forman's combinatorial Ricci curvature (Theorem 2.2)
//!   on unweighted or positively weighted graphs and 2-complexes, reusing
//!   [`OrientedEdge`] and [`OrientedFace`] from `space::spectral_hodge`.
//! - [`ollivier_ricci_curvature`]: Ollivier-Ricci curvature with configurable laziness
//!   `alpha` in `[0, 1)` over shortest-path metric, reusing `topology::transport`.

use super::{OrientedEdge, OrientedFace, SpaceReader};
use crate::topology::transport::{dijkstra_from, sinkhorn_transport};
use higher_graphen_core::{CoreError, Id, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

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

/// Input parameters for Ollivier-Ricci curvature over a [`SpaceReader`] graph.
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

/// Deterministic Ollivier-Ricci curvature report over a [`SpaceReader`] graph.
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

fn validate_face_boundary(face: &OrientedFace, edges: &[OrientedEdge]) -> Result<()> {
    if face.boundary_edges.len() < 3 {
        return Err(bad_field(
            "curvature.faces_2",
            "face boundary must contain at least 3 edges",
        ));
    }
    let mut seen = BTreeSet::new();
    let mut net_incidence: BTreeMap<usize, i64> = BTreeMap::new();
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
        *net_incidence.entry(edges[ei].from_idx).or_insert(0) -= s;
        *net_incidence.entry(edges[ei].to_idx).or_insert(0) += s;
    }
    if net_incidence.values().any(|&v| v != 0) {
        return Err(bad_field(
            "curvature.faces_2",
            "face boundary is not closed (B_1 * B_2 != 0)",
        ));
    }
    Ok(())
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

    fn parallel_penalty(&self, ei: usize) -> Result<f64> {
        let edge = &self.edges[ei];
        let mut shared_vertices: BTreeMap<usize, f64> = BTreeMap::new();
        for &v in &[edge.from_idx, edge.to_idx] {
            for &other in &self.vertex_edges[v] {
                if other != ei {
                    *shared_vertices.entry(other).or_insert(0.0) += self.v_weights[v];
                }
            }
        }
        let w_e = self.e_weights[ei];
        let sqrt_we = w_e.sqrt();
        let mut shared_faces: BTreeMap<usize, f64> = BTreeMap::new();
        for &fi in &self.edge_faces[ei] {
            let scaled_fw = (w_e / self.f_weights[fi]) * sqrt_we;
            for &(other, _) in &self.faces[fi].boundary_edges {
                if other != ei {
                    *shared_faces.entry(other).or_insert(0.0) += scaled_fw;
                }
            }
        }
        let mut penalty = 0.0f64;
        for (&other, &v_sum) in &shared_vertices {
            if !shared_faces.contains_key(&other) {
                // Distribute w_e inside: w_e * v_sum / sqrt(w_e * w_other) = v_sum * sqrt(w_e) / sqrt(w_other).
                let term = v_sum * (sqrt_we / self.e_weights[other].sqrt());
                penalty = ensure_finite("curvature.numeric_range", penalty + term)?;
            }
        }
        for (&other, &scaled_f_sum) in &shared_faces {
            if !shared_vertices.contains_key(&other) {
                // Distribute w_e inside: (w_e / w_f) * sqrt(w_e) * sqrt(w_other).
                let term = scaled_f_sum * self.e_weights[other].sqrt();
                penalty = ensure_finite("curvature.numeric_range", penalty + term)?;
            }
        }
        Ok(penalty)
    }

    fn edge_curvature(&self, ei: usize) -> Result<f64> {
        let edge = &self.edges[ei];
        let w_e = self.e_weights[ei];
        let mut coface_term = 0.0f64;
        for &fi in &self.edge_faces[ei] {
            let term = (w_e / self.f_weights[fi]) * w_e;
            coface_term = ensure_finite("curvature.numeric_range", coface_term + term)?;
        }
        let face_term = ensure_finite(
            "curvature.numeric_range",
            self.v_weights[edge.from_idx] + self.v_weights[edge.to_idx],
        )?;
        let penalty = self.parallel_penalty(ei)?;
        ensure_finite("curvature.numeric_range", coface_term + face_term - penalty)
    }
}

fn build_witness_lists(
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
/// Parallel-edge terms distribute `w_e` into square-root ratios to avoid
/// intermediate overflow/underflow at extreme weight scales. Witness lists use
/// [`DEFAULT_WITNESS_TOLERANCE`] (`1e-9`) as their absolute cutoff.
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

fn validate_ollivier_params(input: &OllivierRicciInput) -> Result<()> {
    if !input.alpha.is_finite() || !(0.0..1.0).contains(&input.alpha) {
        return Err(bad_field(
            "curvature.alpha",
            "alpha must be finite and in [0.0, 1.0)",
        ));
    }
    if !input.epsilon.is_finite() || input.epsilon <= 0.0 {
        return Err(bad_field(
            "curvature.epsilon",
            "epsilon must be strictly positive and finite",
        ));
    }
    if input.max_iter == 0 {
        return Err(bad_field("curvature.max_iter", "max_iter must be >= 1"));
    }
    if !input.tolerance.is_finite() || input.tolerance < 0.0 {
        return Err(bad_field(
            "curvature.tolerance",
            "tolerance must be non-negative and finite",
        ));
    }
    Ok(())
}

type SimpleGraphEdge = (usize, usize, Id, f64);
type WeightedAdjList = Vec<Vec<(usize, f64)>>;
type LoadedSimpleGraph = (Vec<Id>, WeightedAdjList, Vec<SimpleGraphEdge>);

fn register_undirected_pair(
    pairs: &mut BTreeMap<(usize, usize), (Id, f64)>,
    u: usize,
    v: usize,
    edge_id: Id,
    weight: f64,
) {
    let key = if u < v { (u, v) } else { (v, u) };
    pairs
        .entry(key)
        .and_modify(|existing| {
            let better = weight < existing.1
                || (weight.total_cmp(&existing.1) == std::cmp::Ordering::Equal
                    && edge_id < existing.0);
            if better {
                *existing = (edge_id.clone(), weight);
            }
        })
        .or_insert((edge_id, weight));
}

fn load_simple_undirected_graph<R: SpaceReader + ?Sized>(
    reader: &R,
    space_id: &Id,
    relation_types: &[String],
) -> Result<LoadedSimpleGraph> {
    let cells = reader.list_cells_in_space(space_id)?;
    let cell_ids: Vec<Id> = cells.into_iter().map(|c| c.id).collect();
    let index: BTreeMap<Id, usize> = cell_ids
        .iter()
        .cloned()
        .enumerate()
        .map(|(i, id)| (id, i))
        .collect();
    let allowed: BTreeSet<&str> = relation_types.iter().map(String::as_str).collect();
    let mut pairs: BTreeMap<(usize, usize), (Id, f64)> = BTreeMap::new();
    for edge in reader.list_incidences_in_space(space_id)? {
        if !allowed.is_empty() && !allowed.contains(edge.relation_type.as_str()) {
            continue;
        }
        let w = edge.weight.unwrap_or(1.0);
        if !w.is_finite() || w <= 0.0 {
            return Err(bad_field(
                "curvature.edge_weight",
                "incidence weights must be strictly positive and finite",
            ));
        }
        if edge.from_cell_id == edge.to_cell_id {
            continue;
        }
        if let (Some(&u), Some(&v)) = (index.get(&edge.from_cell_id), index.get(&edge.to_cell_id)) {
            register_undirected_pair(&mut pairs, u, v, edge.id, w);
        }
    }
    let mut adj = vec![Vec::new(); cell_ids.len()];
    let mut edges = Vec::with_capacity(pairs.len());
    for ((u, v), (edge_id, w)) in pairs {
        adj[u].push((v, w));
        adj[v].push((u, w));
        edges.push((u, v, edge_id, w));
    }
    Ok((cell_ids, adj, edges))
}

fn lazy_neighbor_measure(
    adj: &[Vec<(usize, f64)>],
    node: usize,
    alpha: f64,
) -> (Vec<usize>, Vec<f64>) {
    let mut support: BTreeMap<usize, f64> = BTreeMap::new();
    if alpha > 0.0 {
        support.insert(node, alpha);
    }
    let deg = adj[node].len();
    if deg > 0 {
        let share = (1.0 - alpha) / (deg as f64);
        for &(nbr, _) in &adj[node] {
            *support.entry(nbr).or_insert(0.0) += share;
        }
    } else {
        support.insert(node, 1.0);
    }
    let indices: Vec<usize> = support.keys().copied().collect();
    let weights: Vec<f64> = support.values().copied().collect();
    (indices, weights)
}

fn compute_edge_ollivier(
    adj: &[Vec<(usize, f64)>],
    dists: &[Vec<f64>],
    u: usize,
    v: usize,
    input: &OllivierRicciInput,
) -> Result<(f64, f64, bool)> {
    let d_uv = dists[u][v];
    if !d_uv.is_finite() || d_uv <= 0.0 {
        return Err(bad_field(
            "curvature.numeric_range",
            "shortest-path edge distance must be strictly positive and finite",
        ));
    }
    let (src_nodes, src_weights) = lazy_neighbor_measure(adj, u, input.alpha);
    let (tgt_nodes, tgt_weights) = lazy_neighbor_measure(adj, v, input.alpha);
    let cost_matrix: Vec<Vec<f64>> = src_nodes
        .iter()
        .map(|&si| tgt_nodes.iter().map(|&tj| dists[si][tj]).collect())
        .collect();
    let rep = sinkhorn_transport(
        &src_weights,
        &tgt_weights,
        &cost_matrix,
        input.epsilon,
        input.max_iter,
        input.tolerance,
    )?;
    let curvature = ensure_finite("curvature.numeric_range", 1.0 - (rep.transport_cost / d_uv))?;
    Ok((curvature, rep.marginal_error, rep.converged))
}

/// Computes Ollivier-Ricci curvature over the simple undirected projection of a
/// [`SpaceReader`] space using lazy random-walk measures and biased entropic
/// Sinkhorn transport (`topology::transport::sinkhorn_transport`) over the
/// shortest-path ground metric.
///
/// Projection contract:
/// - All incidences in `space_id` matching `relation_types` (when non-empty) are
///   treated as undirected regardless of [`super::IncidenceOrientation`].
/// - Self-loops (`from_cell_id == to_cell_id`) are omitted.
/// - Parallel edges between the same unordered vertex pair `{u, v}` collapse to
///   a single representative chosen by smallest positive finite weight, then
///   lexicographically smallest `edge_id`.
/// - Witness lists use [`DEFAULT_WITNESS_TOLERANCE`] (`1e-9`) as their cutoff.
pub fn ollivier_ricci_curvature<R: SpaceReader + ?Sized>(
    reader: &R,
    input: &OllivierRicciInput,
) -> Result<OllivierRicciReport> {
    if reader.get_space(&input.space_id)?.is_none() {
        return Err(bad_field(
            "curvature.space_id",
            format!("space {} does not exist", input.space_id),
        ));
    }
    validate_ollivier_params(input)?;
    let (cell_ids, adj, edges) =
        load_simple_undirected_graph(reader, &input.space_id, &input.relation_types)?;
    let active_nodes: BTreeSet<usize> = edges.iter().flat_map(|&(u, v, _, _)| [u, v]).collect();
    let mut dists = vec![Vec::new(); cell_ids.len()];
    for node in active_nodes {
        dists[node] = dijkstra_from(&adj, node);
    }
    let mut edge_curvatures = BTreeMap::new();
    let mut witnesses = Vec::with_capacity(edges.len());
    let mut values = Vec::with_capacity(edges.len());
    let mut max_marginal_error = 0.0f64;
    let mut all_converged = true;
    for (u, v, edge_id, _) in edges {
        let (k, err, conv) = compute_edge_ollivier(&adj, &dists, u, v, input)?;
        max_marginal_error = max_marginal_error.max(err);
        all_converged = all_converged && conv;
        edge_curvatures.insert(edge_id.clone(), k);
        witnesses.push(CurvatureEdgeWitness {
            edge_id,
            from_cell_id: cell_ids[u].clone(),
            to_cell_id: cell_ids[v].clone(),
            curvature: k,
        });
        values.push(k);
    }
    let vertex_curvatures = aggregate_vertex_curvatures(&cell_ids, &witnesses)?;
    let (mean_curvature, min_curvature, max_curvature) = summarize_curvatures(&values)?;
    let (negative_bottlenecks, positive_cores) =
        build_witness_lists(&witnesses, input.max_witnesses);
    Ok(OllivierRicciReport {
        space_id: input.space_id.clone(),
        alpha: input.alpha,
        epsilon: input.epsilon,
        edge_curvatures,
        vertex_curvatures,
        mean_curvature,
        min_curvature,
        max_curvature,
        max_marginal_error,
        all_converged,
        negative_bottlenecks,
        positive_cores,
    })
}
