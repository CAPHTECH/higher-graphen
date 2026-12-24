//! Local spectral analytics over bounded [`SpaceReader`] neighborhoods.
//!
//! Provides deterministic Anderson-Chung-Lang local Personalized PageRank (PPR)
//! and bounded Conjugate-Gradient effective resistance on graph Laplacians.
//! Hodge 1-chain decomposition lives in [`hodge_decompose_1_chains`].

#[path = "spectral_hodge.rs"]
mod hodge;

pub use hodge::{
    hodge_decompose_1_chains, HodgeDecompositionInput, HodgeDecompositionReport, OrientedEdge,
    OrientedFace,
};

use super::{Incidence, IncidenceOrientation, SpaceReader};
use crate::space::traversal::TraversalDirection;
use higher_graphen_core::{CoreError, Id, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// Default teleport probability for local Personalized PageRank.
pub const DEFAULT_PPR_ALPHA: f64 = 0.15;
/// Default residual threshold for local push PPR.
pub const DEFAULT_PPR_EPSILON: f64 = 1e-3;
/// Default maximum push steps for local PPR.
pub const DEFAULT_PPR_MAX_PUSHES: usize = 512;

/// Input parameters for deterministic local Personalized PageRank.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LocalPprInput {
    /// Owning space identifier.
    pub space_id: Id,
    /// Seed cells receiving initial probability mass.
    pub seed_cell_ids: Vec<Id>,
    /// Optional allowed relation types; empty allows all relations.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub relation_types: Vec<String>,
    /// Traversal direction for neighbor expansion.
    pub direction: TraversalDirection,
    /// Teleport probability in `(0.0, 1.0)`.
    pub alpha: f64,
    /// Minimum residual-per-degree ratio required to push mass from a node.
    pub epsilon: f64,
    /// Hard cap on push operations to keep latency bounded.
    pub max_pushes: usize,
    /// Optional cap on returned scored cells.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_results: Option<usize>,
}

impl LocalPprInput {
    /// Creates a local PPR input with safe bounded defaults.
    #[must_use]
    pub fn new(space_id: Id, seed_cell_ids: impl IntoIterator<Item = Id>) -> Self {
        let seeds: BTreeSet<Id> = seed_cell_ids.into_iter().collect();
        Self {
            space_id,
            seed_cell_ids: seeds.into_iter().collect(),
            relation_types: Vec::new(),
            direction: TraversalDirection::Incoming,
            alpha: DEFAULT_PPR_ALPHA,
            epsilon: DEFAULT_PPR_EPSILON,
            max_pushes: DEFAULT_PPR_MAX_PUSHES,
            max_results: None,
        }
    }

    /// Sets traversal direction.
    #[must_use]
    pub fn in_direction(mut self, direction: TraversalDirection) -> Self {
        self.direction = direction;
        self
    }

    /// Sets allowed relation types.
    #[must_use]
    pub fn with_relation_types(mut self, relation_types: impl IntoIterator<Item = String>) -> Self {
        let set: BTreeSet<String> = relation_types.into_iter().collect();
        self.relation_types = set.into_iter().collect();
        self
    }

    /// Sets maximum push operations.
    #[must_use]
    pub fn with_max_pushes(mut self, max_pushes: usize) -> Self {
        self.max_pushes = max_pushes;
        self
    }

    /// Sets teleport factor alpha and residual threshold epsilon.
    #[must_use]
    pub fn with_params(mut self, alpha: f64, epsilon: f64) -> Self {
        self.alpha = alpha;
        self.epsilon = epsilon;
        self
    }

    /// Sets maximum returned scored cells.
    #[must_use]
    pub fn with_max_results(mut self, max_results: usize) -> Self {
        self.max_results = Some(max_results);
        self
    }
}

/// PPR score assigned to a single cell.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CellScore {
    /// Scored cell identifier.
    pub cell_id: Id,
    /// Deterministic PPR probability score.
    pub score: f64,
}

/// Output report for local Personalized PageRank.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LocalPprReport {
    /// Scored cells sorted by descending score, then lexicographical `cell_id`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scores: Vec<CellScore>,
    /// Unpushed residual probability mass remaining when stopped.
    pub residual_mass: f64,
    /// Number of push operations executed.
    pub pushes_used: usize,
    /// True if stopped by `max_pushes` or `max_results`.
    pub truncated: bool,
    /// Structured diagnostics describing bounds or missing seeds.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub obstructions: Vec<String>,
}

/// Input parameters for bounded effective resistance computation.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EffectiveResistanceInput {
    /// Owning space identifier.
    pub space_id: Id,
    /// Source seed cells anchoring the induced subgraph.
    pub seed_cell_ids: Vec<Id>,
    /// Target cells to measure effective resistance against from seeds.
    pub target_cell_ids: Vec<Id>,
    /// Optional allowed relation types; empty allows all relations.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub relation_types: Vec<String>,
    /// Maximum cells admitted into the induced undirected subgraph.
    pub max_cells: usize,
    /// Maximum Conjugate Gradient iterations per source solve.
    pub max_iterations: usize,
    /// Relative residual stopping tolerance for Conjugate Gradient.
    pub tolerance: f64,
}

impl EffectiveResistanceInput {
    /// Creates an effective-resistance input with bounded defaults.
    #[must_use]
    pub fn new(
        space_id: Id,
        seed_cell_ids: impl IntoIterator<Item = Id>,
        target_cell_ids: impl IntoIterator<Item = Id>,
    ) -> Self {
        let seeds: BTreeSet<Id> = seed_cell_ids.into_iter().collect();
        let targets: BTreeSet<Id> = target_cell_ids.into_iter().collect();
        Self {
            space_id,
            seed_cell_ids: seeds.into_iter().collect(),
            target_cell_ids: targets.into_iter().collect(),
            relation_types: Vec::new(),
            max_cells: 160,
            max_iterations: 120,
            tolerance: 1e-6,
        }
    }

    /// Sets allowed relation types.
    #[must_use]
    pub fn with_relation_types(mut self, relation_types: impl IntoIterator<Item = String>) -> Self {
        let set: BTreeSet<String> = relation_types.into_iter().collect();
        self.relation_types = set.into_iter().collect();
        self
    }

    /// Sets maximum admitted cells.
    #[must_use]
    pub fn with_max_cells(mut self, max_cells: usize) -> Self {
        self.max_cells = max_cells;
        self
    }
}

/// Effective electrical resistance between a pair of cells.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResistancePair {
    /// Source cell identifier.
    pub source_cell_id: Id,
    /// Target cell identifier.
    pub target_cell_id: Id,
    /// Effective resistance value (smaller means tighter multi-path coupling).
    pub resistance: f64,
    /// True when both endpoints belong to the same connected component of the bounded subgraph.
    pub connected: bool,
}

/// Output report for bounded effective resistance computation.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EffectiveResistanceReport {
    /// Pairwise effective resistances sorted deterministically.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pair_resistances: Vec<ResistancePair>,
    /// Number of nodes in the bounded induced subgraph.
    pub node_count: usize,
    /// Number of undirected edges in the bounded induced subgraph.
    pub edge_count: usize,
    /// Total Conjugate Gradient iterations used across solves.
    pub iterations_used: usize,
    /// Maximum final residual across solves.
    pub max_residual: f64,
    /// True if subgraph admission or solver iterations hit configured bounds.
    pub truncated: bool,
    /// Structured bounds/disconnect diagnostics.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub obstructions: Vec<String>,
}

fn validate_ppr_input(input: &LocalPprInput) -> Result<()> {
    if !(input.alpha > 0.0 && input.alpha < 1.0) {
        return Err(CoreError::MalformedField {
            field: "local_ppr.alpha".to_owned(),
            reason: "alpha must be strictly between 0.0 and 1.0".to_owned(),
        });
    }
    if !input.epsilon.is_finite() || input.epsilon <= 0.0 {
        return Err(CoreError::MalformedField {
            field: "local_ppr.epsilon".to_owned(),
            reason: "epsilon must be positive".to_owned(),
        });
    }
    Ok(())
}

fn edge_neighbor(edge: &Incidence, current: &Id, direction: TraversalDirection) -> Option<Id> {
    if edge.orientation == IncidenceOrientation::Undirected {
        return if &edge.from_cell_id == current {
            Some(edge.to_cell_id.clone())
        } else {
            Some(edge.from_cell_id.clone())
        };
    }
    match direction {
        TraversalDirection::Outgoing => {
            (&edge.from_cell_id == current).then(|| edge.to_cell_id.clone())
        }
        TraversalDirection::Incoming => {
            (&edge.to_cell_id == current).then(|| edge.from_cell_id.clone())
        }
        TraversalDirection::Both => {
            if &edge.from_cell_id == current {
                Some(edge.to_cell_id.clone())
            } else {
                Some(edge.from_cell_id.clone())
            }
        }
    }
}

fn load_neighbors_cached<R: SpaceReader>(
    reader: &R,
    input: &LocalPprInput,
    node: &Id,
    cache: &mut BTreeMap<Id, Vec<Id>>,
) -> Result<Vec<Id>> {
    if let Some(cached) = cache.get(node) {
        return Ok(cached.clone());
    }
    let edges = reader.incident_edges(
        &input.space_id,
        node,
        input.direction,
        &input.relation_types,
    )?;
    let mut nbrs = BTreeSet::new();
    for edge in &edges {
        if let Some(next) = edge_neighbor(edge, node, input.direction) {
            if &next != node {
                nbrs.insert(next);
            }
        }
    }
    let out: Vec<Id> = nbrs.into_iter().collect();
    cache.insert(node.clone(), out.clone());
    Ok(out)
}

struct PprState {
    estimate: BTreeMap<Id, f64>,
    residual: BTreeMap<Id, f64>,
    active: BTreeSet<Id>,
    neighbor_cache: BTreeMap<Id, Vec<Id>>,
}

fn ppr_push_step(
    node: &Id,
    neighbors: &[Id],
    seeds: &BTreeSet<Id>,
    alpha: f64,
    epsilon: f64,
    state: &mut PprState,
) {
    let r = state.residual.remove(node).unwrap_or(0.0);
    *state.estimate.entry(node.clone()).or_insert(0.0) += alpha * r;
    let (targets, count): (Box<dyn Iterator<Item = &Id>>, usize) = if neighbors.is_empty() {
        (Box::new(seeds.iter()), seeds.len())
    } else {
        (Box::new(neighbors.iter()), neighbors.len())
    };
    if count == 0 {
        return;
    }
    let mass = (1.0 - alpha) * r / (count as f64);
    for nbr in targets {
        let entry = state.residual.entry(nbr.clone()).or_insert(0.0);
        *entry += mass;
        let deg = state.neighbor_cache.get(nbr).map_or(1, |v| v.len().max(1));
        if *entry / (deg as f64) >= epsilon {
            state.active.insert(nbr.clone());
        }
    }
}

/// Runs deterministic Anderson-Chung-Lang local push Personalized PageRank
/// without loading the entire space.
pub fn local_ppr_in<R: SpaceReader>(reader: &R, input: &LocalPprInput) -> Result<LocalPprReport> {
    validate_ppr_input(input)?;
    let mut obstructions = Vec::new();
    let seeds: BTreeSet<Id> = input.seed_cell_ids.iter().cloned().collect();
    if seeds.is_empty() {
        obstructions.push("empty_seed_set".to_owned());
        return Ok(LocalPprReport {
            scores: Vec::new(),
            residual_mass: 0.0,
            pushes_used: 0,
            truncated: false,
            obstructions,
        });
    }
    let init_mass = 1.0 / (seeds.len() as f64);
    let mut state = PprState {
        estimate: BTreeMap::new(),
        residual: BTreeMap::new(),
        active: BTreeSet::new(),
        neighbor_cache: BTreeMap::new(),
    };
    for seed in &seeds {
        state.residual.insert(seed.clone(), init_mass);
        state.active.insert(seed.clone());
    }
    let mut pushes_used = 0usize;
    let mut truncated = false;
    while let Some(node) = state.active.pop_first() {
        if pushes_used >= input.max_pushes {
            truncated = true;
            obstructions.push("max_pushes_reached".to_owned());
            break;
        }
        let nbrs = load_neighbors_cached(reader, input, &node, &mut state.neighbor_cache)?;
        let deg = nbrs.len().max(1) as f64;
        if state.residual.get(&node).copied().unwrap_or(0.0) / deg < input.epsilon {
            continue;
        }
        ppr_push_step(&node, &nbrs, &seeds, input.alpha, input.epsilon, &mut state);
        pushes_used += 1;
    }
    let residual_mass = state.residual.values().sum::<f64>();
    let mut scores: Vec<CellScore> = state
        .estimate
        .into_iter()
        .filter(|(_, s)| *s > 0.0)
        .map(|(cell_id, score)| CellScore { cell_id, score })
        .collect();
    scores.sort_by(|a, b| {
        b.score
            .total_cmp(&a.score)
            .then_with(|| a.cell_id.cmp(&b.cell_id))
    });
    if let Some(limit) = input.max_results {
        if scores.len() > limit {
            scores.truncate(limit);
            truncated = true;
        }
    }
    Ok(LocalPprReport {
        scores,
        residual_mass,
        pushes_used,
        truncated,
        obstructions,
    })
}

type UndirectedSubgraph = (Vec<Id>, BTreeSet<(usize, usize)>, bool);

fn expand_undirected_subgraph<R: SpaceReader>(
    reader: &R,
    input: &EffectiveResistanceInput,
) -> Result<UndirectedSubgraph> {
    let mut visited = BTreeSet::new();
    let mut queue = VecDeque::new();
    for id in input
        .seed_cell_ids
        .iter()
        .chain(input.target_cell_ids.iter())
    {
        if visited.insert(id.clone()) {
            queue.push_back(id.clone());
        }
    }
    let mut truncated = false;
    let mut raw_edges = BTreeSet::new();
    while let Some(curr) = queue.pop_front() {
        let edges = reader.incident_edges(
            &input.space_id,
            &curr,
            TraversalDirection::Both,
            &input.relation_types,
        )?;
        for edge in &edges {
            let nbr = if edge.from_cell_id == curr {
                &edge.to_cell_id
            } else {
                &edge.from_cell_id
            };
            if nbr == &curr {
                continue;
            }
            if !visited.contains(nbr) && visited.len() < input.max_cells {
                visited.insert(nbr.clone());
                queue.push_back(nbr.clone());
            } else if !visited.contains(nbr) {
                truncated = true;
                continue;
            }
            let pair = if curr < *nbr {
                (curr.clone(), nbr.clone())
            } else {
                (nbr.clone(), curr.clone())
            };
            raw_edges.insert(pair);
        }
    }
    let nodes: Vec<Id> = visited.into_iter().collect();
    let idx: BTreeMap<Id, usize> = nodes
        .iter()
        .cloned()
        .enumerate()
        .map(|(i, id)| (id, i))
        .collect();
    let mut indexed_edges = BTreeSet::new();
    for (u, v) in raw_edges {
        if let (Some(&ui), Some(&vi)) = (idx.get(&u), idx.get(&v)) {
            indexed_edges.insert((ui, vi));
        }
    }
    Ok((nodes, indexed_edges, truncated))
}

fn build_adj(n: usize, edges: &BTreeSet<(usize, usize)>) -> Vec<Vec<usize>> {
    let mut adj = vec![Vec::new(); n];
    for &(u, v) in edges {
        adj[u].push(v);
        adj[v].push(u);
    }
    adj
}

fn find_components(adj: &[Vec<usize>]) -> Vec<usize> {
    let mut comp = vec![usize::MAX; adj.len()];
    let mut cid = 0usize;
    for start in 0..adj.len() {
        if comp[start] != usize::MAX {
            continue;
        }
        let mut q = VecDeque::from([start]);
        comp[start] = cid;
        while let Some(u) = q.pop_front() {
            for &v in &adj[u] {
                if comp[v] == usize::MAX {
                    comp[v] = cid;
                    q.push_back(v);
                }
            }
        }
        cid += 1;
    }
    comp
}

fn laplacian_mv(adj: &[Vec<usize>], x: &[f64], reg: f64) -> Vec<f64> {
    let mut y = vec![0.0; adj.len()];
    for (u, nbrs) in adj.iter().enumerate() {
        let mut sum = (nbrs.len() as f64 + reg) * x[u];
        for &v in nbrs {
            sum -= x[v];
        }
        y[u] = sum;
    }
    y
}

fn dot(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b.iter()).map(|(x, y)| x * y).sum()
}

fn solve_cg_laplacian(
    adj: &[Vec<usize>],
    rhs: &[f64],
    max_iters: usize,
    tol: f64,
) -> (Vec<f64>, usize, f64) {
    let n = adj.len();
    let reg = 1e-9;
    let mut x = vec![0.0; n];
    let mut r = rhs.to_vec();
    let mut p = r.clone();
    let mut rs_old = dot(&r, &r);
    let mut iters = 0usize;
    for _ in 0..max_iters {
        if rs_old.sqrt() <= tol {
            break;
        }
        let ap = laplacian_mv(adj, &p, reg);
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

/// Computes bounded effective electrical resistances between seed and target cells
/// using deterministic Conjugate Gradient on the regularized Laplacian of the induced subgraph.
pub fn effective_resistance_in<R: SpaceReader>(
    reader: &R,
    input: &EffectiveResistanceInput,
) -> Result<EffectiveResistanceReport> {
    let (nodes, edges, truncated) = expand_undirected_subgraph(reader, input)?;
    let node_index: BTreeMap<Id, usize> = nodes
        .iter()
        .cloned()
        .enumerate()
        .map(|(i, id)| (id, i))
        .collect();
    let adj = build_adj(nodes.len(), &edges);
    let comp = find_components(&adj);
    let mut obstructions = Vec::new();
    if truncated {
        obstructions.push("subgraph_max_cells_reached".to_owned());
    }
    let mut pairs = Vec::new();
    let mut total_iters = 0usize;
    let mut max_residual = 0.0f64;
    for src in &input.seed_cell_ids {
        for dst in &input.target_cell_ids {
            if src == dst {
                pairs.push(ResistancePair {
                    source_cell_id: src.clone(),
                    target_cell_id: dst.clone(),
                    resistance: 0.0,
                    connected: true,
                });
                continue;
            }
            let (Some(&si), Some(&di)) = (node_index.get(src), node_index.get(dst)) else {
                pairs.push(ResistancePair {
                    source_cell_id: src.clone(),
                    target_cell_id: dst.clone(),
                    resistance: f64::INFINITY,
                    connected: false,
                });
                continue;
            };
            if comp[si] != comp[di] {
                pairs.push(ResistancePair {
                    source_cell_id: src.clone(),
                    target_cell_id: dst.clone(),
                    resistance: f64::INFINITY,
                    connected: false,
                });
                continue;
            }
            let mut rhs = vec![0.0; nodes.len()];
            rhs[si] = 1.0;
            rhs[di] = -1.0;
            let (x, iters, res) =
                solve_cg_laplacian(&adj, &rhs, input.max_iterations, input.tolerance);
            total_iters += iters;
            max_residual = max_residual.max(res);
            pairs.push(ResistancePair {
                source_cell_id: src.clone(),
                target_cell_id: dst.clone(),
                resistance: (x[si] - x[di]).max(0.0),
                connected: true,
            });
        }
    }
    Ok(EffectiveResistanceReport {
        pair_resistances: pairs,
        node_count: nodes.len(),
        edge_count: edges.len(),
        iterations_used: total_iters,
        max_residual,
        truncated,
        obstructions,
    })
}
