//! Entropic optimal transport (log-domain stabilized Sinkhorn) and graph Wasserstein distance.
//!
//! Provides deterministic log-domain Sinkhorn optimal transport over finite
//! discrete distributions and shortest-path entropic transport cost over any
//! [`SpaceReader`].
//!
//! Note: [`SinkhornTransportReport::transport_cost`] and
//! [`SpaceWassersteinReport::distance`] return the unregularized cost
//! `⟨P_ε*, C⟩` of the entropic coupling. This is a **biased approximation** to
//! exact Wasserstein-1 and can carry positive entropic bias for `epsilon > 0`
//! (e.g., on a uniform 2-point space with distance `d > 0`,
//! `⟨P_ε*, C⟩ = d / (1 + exp(d / ε)) > 0`), though cases with constant cost over
//! all feasible couplings (such as singleton support, zero-cost transport, or
//! uniform `{0,1} -> {2,3}` on a line with cost `2`) have zero bias for all
//! `epsilon > 0`. Exact metric axioms (identity of indiscernibles and triangle
//! inequality) are **not** guaranteed for any `epsilon > 0`; smaller `epsilon`
//! reduces entropic bias within `f64` precision limits, but never yields an
//! exact metric in general. Non-finite Sinkhorn intermediates/outputs and
//! unrepresentable required shortest-path distances fail closed with a
//! numeric-range error, whereas nonessential overflowing Dijkstra candidate
//! walks (such as reverse walks on `1e308` edges) are skipped.
//! Converting internal centered log potentials back to physical `dual_u` /
//! `dual_v` can also lose reconstruction fidelity across extreme `f64` ranges,
//! including tiny subnormal `epsilon` or normal `epsilon` with large cost
//! offsets (e.g. `cost ≈ 1e16, eps = 17` where `(cost / eps) * eps` drops ULPs).

use crate::space::{Incidence, IncidenceOrientation, SpaceReader, TraversalDirection};
use higher_graphen_core::{CoreError, Id, Result};
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap};

/// Result of log-domain stabilized Sinkhorn entropic optimal transport.
///
/// Dual potentials `dual_u` / `dual_v` satisfy
/// `coupling[i][j] = exp((dual_u[i] + dual_v[j] - cost[i][j]) / epsilon)` on
/// positive-mass support for well-conditioned inputs; extreme `f64` scales —
/// including subnormal `epsilon` or large cost offsets even with normal
/// `epsilon` (e.g., `cost ≈ 1e16, epsilon = 17`) — can lose mantissa fidelity
/// when converting internal log potentials back to physical `dual_u` / `dual_v`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SinkhornTransportReport {
    /// Transport coupling matrix aligned with `(source, target)`.
    pub coupling: Vec<Vec<f64>>,
    /// Unregularized transport cost `sum_{i,j} coupling[i][j] * cost[i][j]`.
    pub transport_cost: f64,
    /// Total L1 marginal conservation error (`row_err + col_err`).
    pub marginal_error: f64,
    /// Number of Sinkhorn iterations executed.
    pub iterations: usize,
    /// True when `marginal_error <= tolerance` before exhausting `max_iter`.
    pub converged: bool,
    /// Dual potential vector `u` associated with the source marginal (`0.0` on zero-mass support).
    pub dual_u: Vec<f64>,
    /// Dual potential vector `v` associated with the target marginal (`0.0` on zero-mass support).
    pub dual_v: Vec<f64>,
}

/// Input parameters for computing Sinkhorn-regularized Wasserstein distance on a space.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpaceWassersteinInput {
    /// Owning space identifier.
    pub space_id: Id,
    /// Non-negative finite source weights keyed by cell identifier.
    pub source_weights: BTreeMap<Id, f64>,
    /// Non-negative finite target weights keyed by cell identifier.
    pub target_weights: BTreeMap<Id, f64>,
    /// Traversal direction for shortest-path ground distances.
    pub direction: TraversalDirection,
    /// Optional allowed relation types; empty allows all relation types.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub relation_types: Vec<String>,
    /// Strictly positive finite entropic regularization parameter.
    pub epsilon: f64,
    /// Maximum number of Sinkhorn iterations (`>= 1`).
    pub max_iter: usize,
    /// Non-negative finite marginal conservation stopping tolerance.
    pub tolerance: f64,
}

impl SpaceWassersteinInput {
    /// Creates an undirected shortest-path Wasserstein input with safe defaults.
    #[must_use]
    pub fn new(
        space_id: Id,
        source_weights: BTreeMap<Id, f64>,
        target_weights: BTreeMap<Id, f64>,
    ) -> Self {
        Self {
            space_id,
            source_weights,
            target_weights,
            direction: TraversalDirection::Both,
            relation_types: Vec::new(),
            epsilon: 0.05,
            max_iter: 1000,
            tolerance: 1e-7,
        }
    }

    /// Sets traversal direction for the ground shortest-path metric.
    #[must_use]
    pub fn in_direction(mut self, direction: TraversalDirection) -> Self {
        self.direction = direction;
        self
    }

    /// Sets allowed relation types for the ground shortest-path metric.
    #[must_use]
    pub fn with_relation_types(mut self, relation_types: impl IntoIterator<Item = String>) -> Self {
        let set: BTreeSet<String> = relation_types.into_iter().collect();
        self.relation_types = set.into_iter().collect();
        self
    }

    /// Sets entropic regularization, iteration limit, and tolerance.
    #[must_use]
    pub fn with_sinkhorn_params(mut self, epsilon: f64, max_iter: usize, tolerance: f64) -> Self {
        self.epsilon = epsilon;
        self.max_iter = max_iter;
        self.tolerance = tolerance;
        self
    }
}

/// Output report for Sinkhorn-regularized entropic transport over a space.
///
/// `distance` equals `transport.transport_cost` (the unregularized cost of the
/// entropic coupling), which is a biased approximation to exact Wasserstein-1
/// and does not strictly satisfy metric axioms for arbitrary `epsilon > 0`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpaceWassersteinReport {
    /// Owning space identifier.
    pub space_id: Id,
    /// Ordered positive-mass source cell identifiers.
    pub source_cells: Vec<Id>,
    /// Ordered positive-mass target cell identifiers.
    pub target_cells: Vec<Id>,
    /// Shortest-path ground cost matrix (`source_cells × target_cells`).
    pub cost_matrix: Vec<Vec<f64>>,
    /// Entropic optimal transport solution.
    pub transport: SinkhornTransportReport,
    /// Biased entropic approximation to Wasserstein-1 (`transport.transport_cost`).
    pub distance: f64,
}

#[derive(Clone, Copy, Debug)]
struct MinDistEntry {
    dist: f64,
    node: usize,
}

impl PartialEq for MinDistEntry {
    fn eq(&self, other: &Self) -> bool {
        self.dist.total_cmp(&other.dist) == Ordering::Equal && self.node == other.node
    }
}

impl Eq for MinDistEntry {}

impl Ord for MinDistEntry {
    fn cmp(&self, other: &Self) -> Ordering {
        other
            .dist
            .total_cmp(&self.dist)
            .then_with(|| other.node.cmp(&self.node))
    }
}

impl PartialOrd for MinDistEntry {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

fn bad_field(field: &str, reason: impl Into<String>) -> CoreError {
    CoreError::MalformedField {
        field: field.to_owned(),
        reason: reason.into(),
    }
}

fn validate_sinkhorn_scalars(epsilon: f64, max_iter: usize, tolerance: f64) -> Result<()> {
    if !epsilon.is_finite() || epsilon <= 0.0 {
        return Err(bad_field(
            "transport.epsilon",
            "epsilon must be strictly positive and finite",
        ));
    }
    if max_iter == 0 {
        return Err(bad_field("transport.max_iter", "max_iter must be >= 1"));
    }
    if !tolerance.is_finite() || tolerance < 0.0 {
        return Err(bad_field(
            "transport.tolerance",
            "tolerance must be non-negative and finite",
        ));
    }
    Ok(())
}

fn validate_and_normalize_weights(field: &str, weights: &[f64]) -> Result<Vec<f64>> {
    if weights.is_empty() {
        return Err(bad_field(field, "weight vector must not be empty"));
    }
    let mut sum = 0.0f64;
    for &w in weights {
        if !w.is_finite() || w < 0.0 {
            return Err(bad_field(
                field,
                "all weights must be finite and non-negative",
            ));
        }
        sum += w;
    }
    if !sum.is_finite() || sum <= 0.0 {
        return Err(bad_field(field, "total weight must be finite and > 0"));
    }
    let mut probs = Vec::with_capacity(weights.len());
    for &w in weights {
        let p = w / sum;
        if !p.is_finite() {
            return Err(bad_field(field, "normalized weight must be finite"));
        }
        if w > 0.0 && p == 0.0 {
            return Err(bad_field(
                field,
                "positive weight underflowed to zero during probability normalization",
            ));
        }
        probs.push(p);
    }
    Ok(probs)
}

fn validate_cost_matrix(
    cost_matrix: &[Vec<f64>],
    rows: usize,
    cols: usize,
    epsilon: f64,
) -> Result<()> {
    if cost_matrix.len() != rows {
        return Err(bad_field(
            "transport.cost_matrix",
            "cost matrix row count must match source length",
        ));
    }
    for row in cost_matrix {
        validate_cost_row(row, cols, epsilon)?;
    }
    Ok(())
}

fn validate_cost_row(row: &[f64], cols: usize, epsilon: f64) -> Result<()> {
    if row.len() != cols {
        return Err(bad_field(
            "transport.cost_matrix",
            "cost matrix column count must match target length",
        ));
    }
    for &c in row {
        if !c.is_finite() || c < 0.0 {
            return Err(bad_field(
                "transport.cost_matrix",
                "all costs must be finite and non-negative",
            ));
        }
        if !(c / epsilon).is_finite() {
            return Err(bad_field(
                "transport.cost_matrix",
                "cost / epsilon overflows floating-point range",
            ));
        }
    }
    Ok(())
}

fn logsumexp(values: &[f64]) -> f64 {
    let mut max_val = f64::NEG_INFINITY;
    for &v in values {
        if v > max_val {
            max_val = v;
        }
    }
    let sum: f64 = values.iter().map(|&v| (v - max_val).exp()).sum();
    max_val + sum.ln()
}

fn active_support(probs: &[f64]) -> (Vec<usize>, Vec<f64>) {
    let mut indices = Vec::new();
    let mut log_probs = Vec::new();
    for (idx, &p) in probs.iter().enumerate() {
        if p > 0.0 {
            indices.push(idx);
            log_probs.push(p.ln());
        }
    }
    (indices, log_probs)
}

fn ensure_finite_scalar(field: &str, value: f64) -> Result<f64> {
    if value.is_finite() {
        Ok(value)
    } else {
        Err(bad_field(
            field,
            "numeric range overflow produced non-finite value",
        ))
    }
}

fn update_log_u(
    u_tilde: &mut [f64],
    v_tilde: &[f64],
    log_a: &[f64],
    scaled_cost: &[Vec<f64>],
    scratch: &mut [f64],
) -> Result<()> {
    for (i, u_i) in u_tilde.iter_mut().enumerate() {
        for (j, slot) in scratch.iter_mut().enumerate() {
            *slot =
                ensure_finite_scalar("transport.numeric_range", v_tilde[j] - scaled_cost[i][j])?;
        }
        let lse = ensure_finite_scalar("transport.numeric_range", logsumexp(scratch))?;
        *u_i = ensure_finite_scalar("transport.numeric_range", log_a[i] - lse)?;
    }
    Ok(())
}

fn update_log_v(
    v_tilde: &mut [f64],
    u_tilde: &[f64],
    log_b: &[f64],
    scaled_cost: &[Vec<f64>],
    scratch: &mut [f64],
) -> Result<()> {
    for (j, v_j) in v_tilde.iter_mut().enumerate() {
        for (i, slot) in scratch.iter_mut().enumerate() {
            *slot =
                ensure_finite_scalar("transport.numeric_range", u_tilde[i] - scaled_cost[i][j])?;
        }
        let lse = ensure_finite_scalar("transport.numeric_range", logsumexp(scratch))?;
        *v_j = ensure_finite_scalar("transport.numeric_range", log_b[j] - lse)?;
    }
    Ok(())
}

fn center_potentials(u_tilde: &mut [f64], v_tilde: &mut [f64]) -> Result<()> {
    let mut min_u = f64::INFINITY;
    let mut max_u = f64::NEG_INFINITY;
    for &u_i in u_tilde.iter() {
        min_u = min_u.min(u_i);
        max_u = max_u.max(u_i);
    }
    // Halving before addition prevents overflow for finite extremes such as 1e308.
    let shift = ensure_finite_scalar("transport.numeric_range", 0.5 * min_u + 0.5 * max_u)?;
    for u_i in u_tilde.iter_mut() {
        *u_i = ensure_finite_scalar("transport.numeric_range", *u_i - shift)?;
    }
    for v_j in v_tilde.iter_mut() {
        *v_j = ensure_finite_scalar("transport.numeric_range", *v_j + shift)?;
    }
    Ok(())
}

fn compute_marginal_error(
    u_tilde: &[f64],
    v_tilde: &[f64],
    scaled_cost: &[Vec<f64>],
    a: &[f64],
    b: &[f64],
) -> Result<f64> {
    let m = u_tilde.len();
    let n = v_tilde.len();
    let mut row_sums = vec![0.0f64; m];
    let mut col_sums = vec![0.0f64; n];
    for i in 0..m {
        for j in 0..n {
            let log_p = ensure_finite_scalar(
                "transport.numeric_range",
                u_tilde[i] + v_tilde[j] - scaled_cost[i][j],
            )?;
            let p = ensure_finite_scalar("transport.numeric_range", log_p.exp())?;
            row_sums[i] += p;
            col_sums[j] += p;
        }
    }
    let row_err: f64 = row_sums
        .iter()
        .zip(a.iter())
        .map(|(s, target)| (s - target).abs())
        .sum();
    let col_err: f64 = col_sums
        .iter()
        .zip(b.iter())
        .map(|(s, target)| (s - target).abs())
        .sum();
    ensure_finite_scalar("transport.numeric_range", row_err + col_err)
}

struct SinkhornSolution<'a> {
    full_m: usize,
    full_n: usize,
    src_idx: &'a [usize],
    tgt_idx: &'a [usize],
    u_tilde: &'a [f64],
    v_tilde: &'a [f64],
    cost_matrix: &'a [Vec<f64>],
    epsilon: f64,
    marginal_error: f64,
    iterations: usize,
    converged: bool,
}

fn expand_sinkhorn_report(sol: SinkhornSolution<'_>) -> Result<SinkhornTransportReport> {
    let mut coupling = vec![vec![0.0f64; sol.full_n]; sol.full_m];
    let mut dual_u = vec![0.0f64; sol.full_m];
    let mut dual_v = vec![0.0f64; sol.full_n];
    let mut transport_cost = 0.0f64;
    for (ai, &i) in sol.src_idx.iter().enumerate() {
        dual_u[i] = ensure_finite_scalar("transport.dual_u", sol.epsilon * sol.u_tilde[ai])?;
        for (bj, &j) in sol.tgt_idx.iter().enumerate() {
            let log_p = ensure_finite_scalar(
                "transport.coupling",
                sol.u_tilde[ai] + sol.v_tilde[bj] - sol.cost_matrix[i][j] / sol.epsilon,
            )?;
            let p = ensure_finite_scalar("transport.coupling", log_p.exp())?;
            coupling[i][j] = p;
            transport_cost = ensure_finite_scalar(
                "transport.transport_cost",
                transport_cost + p * sol.cost_matrix[i][j],
            )?;
        }
    }
    for (bj, &j) in sol.tgt_idx.iter().enumerate() {
        dual_v[j] = ensure_finite_scalar("transport.dual_v", sol.epsilon * sol.v_tilde[bj])?;
    }
    let marginal_error = ensure_finite_scalar("transport.marginal_error", sol.marginal_error)?;
    Ok(SinkhornTransportReport {
        coupling,
        transport_cost,
        marginal_error,
        iterations: sol.iterations,
        converged: sol.converged,
        dual_u,
        dual_v,
    })
}

/// Computes log-domain stabilized Sinkhorn entropic optimal transport between two
/// discrete non-negative weight vectors.
///
/// Weights are validated to be non-empty, finite, non-negative, and strictly positive
/// in total mass, then normalized to probability distributions. Note that the returned
/// `transport_cost` is the unregularized cost `⟨P_ε*, C⟩` of the entropic coupling,
/// which carries positive self-transport bias for `epsilon > 0`.
pub fn sinkhorn_transport(
    source: &[f64],
    target: &[f64],
    cost_matrix: &[Vec<f64>],
    epsilon: f64,
    max_iter: usize,
    tolerance: f64,
) -> Result<SinkhornTransportReport> {
    validate_sinkhorn_scalars(epsilon, max_iter, tolerance)?;
    let a = validate_and_normalize_weights("transport.source", source)?;
    let b = validate_and_normalize_weights("transport.target", target)?;
    validate_cost_matrix(cost_matrix, a.len(), b.len(), epsilon)?;
    let (src_idx, log_a) = active_support(&a);
    let (tgt_idx, log_b) = active_support(&b);
    let a_act: Vec<f64> = src_idx.iter().map(|&i| a[i]).collect();
    let b_act: Vec<f64> = tgt_idx.iter().map(|&j| b[j]).collect();
    let scaled_cost: Vec<Vec<f64>> = src_idx
        .iter()
        .map(|&i| {
            tgt_idx
                .iter()
                .map(|&j| cost_matrix[i][j] / epsilon)
                .collect()
        })
        .collect();
    let mut u_tilde = vec![0.0f64; src_idx.len()];
    let mut v_tilde = vec![0.0f64; tgt_idx.len()];
    let mut row_scratch = vec![0.0f64; tgt_idx.len()];
    let mut col_scratch = vec![0.0f64; src_idx.len()];
    let mut iterations = 0usize;
    let mut marginal_error = f64::INFINITY;
    let mut converged = false;
    for iter in 1..=max_iter {
        update_log_u(
            &mut u_tilde,
            &v_tilde,
            &log_a,
            &scaled_cost,
            &mut row_scratch,
        )?;
        update_log_v(
            &mut v_tilde,
            &u_tilde,
            &log_b,
            &scaled_cost,
            &mut col_scratch,
        )?;
        center_potentials(&mut u_tilde, &mut v_tilde)?;
        marginal_error = compute_marginal_error(&u_tilde, &v_tilde, &scaled_cost, &a_act, &b_act)?;
        iterations = iter;
        if marginal_error <= tolerance {
            converged = true;
            break;
        }
    }
    expand_sinkhorn_report(SinkhornSolution {
        full_m: a.len(),
        full_n: b.len(),
        src_idx: &src_idx,
        tgt_idx: &tgt_idx,
        u_tilde: &u_tilde,
        v_tilde: &v_tilde,
        cost_matrix,
        epsilon,
        marginal_error,
        iterations,
        converged,
    })
}

fn validate_space_weights(
    reader: &(impl SpaceReader + ?Sized),
    space_id: &Id,
    field: &str,
    weights: &BTreeMap<Id, f64>,
) -> Result<(Vec<Id>, Vec<f64>)> {
    if weights.is_empty() {
        return Err(bad_field(field, "weight map must not be empty"));
    }
    let mut raw = Vec::with_capacity(weights.len());
    let mut ids = Vec::with_capacity(weights.len());
    for (cell_id, &w) in weights {
        let cell = reader
            .get_cell(cell_id)?
            .ok_or_else(|| bad_field(field, format!("cell {cell_id} does not exist")))?;
        if &cell.space_id != space_id {
            return Err(bad_field(
                field,
                format!(
                    "cell {cell_id} belongs to space {}, expected {space_id}",
                    cell.space_id
                ),
            ));
        }
        raw.push(w);
        ids.push(cell_id.clone());
    }
    let probs = validate_and_normalize_weights(field, &raw)?;
    let mut active_ids = Vec::new();
    let mut active_probs = Vec::new();
    for (cell_id, p) in ids.into_iter().zip(probs) {
        if p > 0.0 {
            active_ids.push(cell_id);
            active_probs.push(p);
        }
    }
    Ok((active_ids, active_probs))
}

fn edge_length(edge: &Incidence, require_positive: bool) -> Result<f64> {
    let w = edge.weight.unwrap_or(1.0);
    if !w.is_finite() || w < 0.0 || (require_positive && w <= 0.0) {
        return Err(bad_field(
            "transport.edge_weight",
            "incidence weights must be finite and valid for shortest-path distances",
        ));
    }
    Ok(w)
}

fn push_directed_edge(adj: &mut [BTreeMap<usize, f64>], from: usize, to: usize, length: f64) {
    adj[from]
        .entry(to)
        .and_modify(|existing| {
            if length < *existing {
                *existing = length;
            }
        })
        .or_insert(length);
}

fn insert_incidence(
    adj: &mut [BTreeMap<usize, f64>],
    index: &BTreeMap<Id, usize>,
    edge: &Incidence,
    direction: TraversalDirection,
    length: f64,
) {
    let (Some(&u), Some(&v)) = (index.get(&edge.from_cell_id), index.get(&edge.to_cell_id)) else {
        return;
    };
    if edge.orientation == IncidenceOrientation::Undirected || direction == TraversalDirection::Both
    {
        push_directed_edge(adj, u, v, length);
        push_directed_edge(adj, v, u, length);
    } else if direction == TraversalDirection::Outgoing {
        push_directed_edge(adj, u, v, length);
    } else {
        push_directed_edge(adj, v, u, length);
    }
}

type WeightedAdjList = Vec<Vec<(usize, f64)>>;

fn build_weighted_adjacency(
    reader: &(impl SpaceReader + ?Sized),
    space_id: &Id,
    direction: TraversalDirection,
    relation_types: &[String],
) -> Result<(BTreeMap<Id, usize>, WeightedAdjList)> {
    let cells = reader.list_cells_in_space(space_id)?;
    let index: BTreeMap<Id, usize> = cells
        .iter()
        .enumerate()
        .map(|(i, c)| (c.id.clone(), i))
        .collect();
    let allowed: BTreeSet<&str> = relation_types.iter().map(String::as_str).collect();
    let mut adj_maps = vec![BTreeMap::new(); cells.len()];
    for edge in reader.list_incidences_in_space(space_id)? {
        if !allowed.is_empty() && !allowed.contains(edge.relation_type.as_str()) {
            continue;
        }
        let len = edge_length(&edge, false)?;
        insert_incidence(&mut adj_maps, &index, &edge, direction, len);
    }
    let adj = adj_maps
        .into_iter()
        .map(|m| m.into_iter().collect())
        .collect();
    Ok((index, adj))
}

pub(crate) fn dijkstra_from(adj: &[Vec<(usize, f64)>], source: usize) -> (Vec<f64>, bool) {
    let mut dist = vec![f64::INFINITY; adj.len()];
    let mut heap = BinaryHeap::new();
    let mut saw_overflow = false;
    dist[source] = 0.0;
    heap.push(MinDistEntry {
        dist: 0.0,
        node: source,
    });
    while let Some(MinDistEntry { dist: d, node: u }) = heap.pop() {
        if d > dist[u] {
            continue;
        }
        for &(v, w) in &adj[u] {
            // Skip candidates that cannot beat dist[v] (avoids reverse-walk overflow on 1e308 edges).
            if dist[v] <= d {
                continue;
            }
            let next = d + w;
            if !next.is_finite() {
                saw_overflow = true;
                continue;
            }
            if next < dist[v] {
                dist[v] = next;
                heap.push(MinDistEntry {
                    dist: next,
                    node: v,
                });
            }
        }
    }
    (dist, saw_overflow)
}

fn is_hop_reachable(adj: &[Vec<(usize, f64)>], source: usize, target: usize) -> bool {
    let mut visited = vec![false; adj.len()];
    let mut stack = vec![source];
    while let Some(u) = stack.pop() {
        if u == target {
            return true;
        }
        if visited[u] {
            continue;
        }
        visited[u] = true;
        for &(v, _) in &adj[u] {
            if !visited[v] {
                stack.push(v);
            }
        }
    }
    false
}

fn build_ground_cost_matrix(
    adj: &[Vec<(usize, f64)>],
    index: &BTreeMap<Id, usize>,
    source_cells: &[Id],
    target_cells: &[Id],
) -> Result<Vec<Vec<f64>>> {
    let mut cost_matrix = Vec::with_capacity(source_cells.len());
    for src in source_cells {
        let src_idx = index
            .get(src)
            .copied()
            .ok_or_else(|| bad_field("transport.source_weights", "missing source cell index"))?;
        let (dists, saw_overflow) = dijkstra_from(adj, src_idx);
        let mut row = Vec::with_capacity(target_cells.len());
        for dst in target_cells {
            let dst_idx = index.get(dst).copied().ok_or_else(|| {
                bad_field("transport.target_weights", "missing target cell index")
            })?;
            let d = dists[dst_idx];
            if !d.is_finite() {
                if saw_overflow && is_hop_reachable(adj, src_idx, dst_idx) {
                    return Err(bad_field(
                        "transport.numeric_range",
                        format!("shortest-path distance from {src} to {dst} overflowed floating-point range"),
                    ));
                }
                return Err(bad_field(
                    "transport.cost_matrix",
                    format!("target cell {dst} is unreachable from source cell {src}"),
                ));
            }
            row.push(d);
        }
        cost_matrix.push(row);
    }
    Ok(cost_matrix)
}

/// Computes a Sinkhorn-regularized entropic approximation to Wasserstein-1 distance
/// between two weighted cell distributions over a [`SpaceReader`] using shortest-path
/// ground distances.
///
/// The returned `distance` is the unregularized cost `⟨P_ε*, C⟩` of the entropic
/// coupling. It can carry positive entropic bias for any `epsilon > 0` (though
/// constant-cost cases such as singleton support, zero-cost transport, or uniform
/// `{0,1} -> {2,3}` on a line have zero bias); smaller `epsilon` reduces bias
/// within `f64` precision limits without yielding an exact metric in general.
pub fn space_wasserstein_distance<R: SpaceReader + ?Sized>(
    reader: &R,
    input: &SpaceWassersteinInput,
) -> Result<SpaceWassersteinReport> {
    if reader.get_space(&input.space_id)?.is_none() {
        return Err(bad_field(
            "transport.space_id",
            format!("space {} does not exist", input.space_id),
        ));
    }
    validate_sinkhorn_scalars(input.epsilon, input.max_iter, input.tolerance)?;
    let (source_cells, source_probs) = validate_space_weights(
        reader,
        &input.space_id,
        "transport.source_weights",
        &input.source_weights,
    )?;
    let (target_cells, target_probs) = validate_space_weights(
        reader,
        &input.space_id,
        "transport.target_weights",
        &input.target_weights,
    )?;
    let (index, adj) = build_weighted_adjacency(
        reader,
        &input.space_id,
        input.direction,
        &input.relation_types,
    )?;
    let cost_matrix = build_ground_cost_matrix(&adj, &index, &source_cells, &target_cells)?;
    let transport = sinkhorn_transport(
        &source_probs,
        &target_probs,
        &cost_matrix,
        input.epsilon,
        input.max_iter,
        input.tolerance,
    )?;
    let distance = transport.transport_cost;
    Ok(SpaceWassersteinReport {
        space_id: input.space_id.clone(),
        source_cells,
        target_cells,
        cost_matrix,
        transport,
        distance,
    })
}
