//! Ollivier-Ricci curvature solver over the simple undirected projection of a [`SpaceReader`].

use super::{
    aggregate_vertex_curvatures, bad_field, build_witness_lists, ensure_finite,
    summarize_curvatures, CurvatureEdgeWitness, OllivierRicciInput, OllivierRicciReport,
};
use crate::space::SpaceReader;
use crate::topology::transport::{dijkstra_from, sinkhorn_transport};
use higher_graphen_core::{Id, Result};
use std::collections::{BTreeMap, BTreeSet};

type SimpleGraphEdge = (usize, usize, Id, f64);
type WeightedAdjList = Vec<Vec<(usize, f64)>>;
type LoadedSimpleGraph = (Vec<Id>, WeightedAdjList, Vec<SimpleGraphEdge>);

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
    let mut cost_matrix = Vec::with_capacity(src_nodes.len());
    for &si in &src_nodes {
        let mut row = Vec::with_capacity(tgt_nodes.len());
        for &tj in &tgt_nodes {
            let d = dists[si][tj];
            if !d.is_finite() {
                return Err(bad_field(
                    "curvature.numeric_range",
                    "shortest-path distance overflowed floating-point range",
                ));
            }
            row.push(d);
        }
        cost_matrix.push(row);
    }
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
///   treated as undirected regardless of [`crate::space::IncidenceOrientation`].
/// - Self-loops (`from_cell_id == to_cell_id`) are omitted.
/// - Parallel edges between the same unordered vertex pair `{u, v}` collapse to
///   a single representative chosen by smallest positive finite weight, then
///   lexicographically smallest `edge_id`.
/// - Witness lists use [`super::DEFAULT_WITNESS_TOLERANCE`] (`1e-9`) as their cutoff.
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
        dists[node] = dijkstra_from(&adj, node).0;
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
