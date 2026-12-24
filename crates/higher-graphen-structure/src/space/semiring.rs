//! Closed-semiring algebraic path solver and minimal why-provenance antichains.

use super::{Incidence, IncidenceOrientation, SpaceReader};
use crate::space::traversal::TraversalDirection;
use higher_graphen_core::{Id, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// Deterministic algebraic semiring `(S, ⊕, ⊗, 0, 1)` for unified graph path queries.
pub trait Semiring: Clone + PartialEq {
    /// Additive identity (`⊥` / unreachable).
    fn zero() -> Self;
    /// Multiplicative identity (`ε` / empty path).
    fn one() -> Self;
    /// Combines alternative paths (`⊕`).
    fn add(&self, other: &Self) -> Self;
    /// Extends a path across an edge (`⊗`).
    fn mul(&self, other: &Self) -> Self;
}

/// Tropical `(min, +)` semiring for shortest weighted paths (`None` = ∞).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct TropicalWeight(pub Option<u64>);

impl Semiring for TropicalWeight {
    fn zero() -> Self {
        Self(None)
    }

    fn one() -> Self {
        Self(Some(0))
    }

    fn add(&self, other: &Self) -> Self {
        match (self.0, other.0) {
            (None, b) => Self(b),
            (a, None) => Self(a),
            (Some(a), Some(b)) => Self(Some(a.min(b))),
        }
    }

    fn mul(&self, other: &Self) -> Self {
        match (self.0, other.0) {
            (Some(a), Some(b)) => Self(Some(a.saturating_add(b))),
            _ => Self(None),
        }
    }
}

/// Fixed-point Viterbi confidence semiring `(max, ×)` over `[0, 1_000_000]`.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ConfidenceWeight(pub u32);

/// Fixed-point scale representing confidence `1.0`.
pub const CONFIDENCE_ONE: u32 = 1_000_000;

impl ConfidenceWeight {
    /// Converts a floating confidence in `[0.0, 1.0]` into deterministic fixed-point representation.
    #[must_use]
    pub fn from_f64(value: f64) -> Self {
        let clamped = value.clamp(0.0, 1.0);
        Self((clamped * (CONFIDENCE_ONE as f64)).round() as u32)
    }

    /// Converts this fixed-point weight back to `f64` in `[0.0, 1.0]`.
    #[must_use]
    pub fn as_f64(self) -> f64 {
        (self.0 as f64) / (CONFIDENCE_ONE as f64)
    }
}

impl Semiring for ConfidenceWeight {
    fn zero() -> Self {
        Self(0)
    }

    fn one() -> Self {
        Self(CONFIDENCE_ONE)
    }

    fn add(&self, other: &Self) -> Self {
        Self(self.0.max(other.0))
    }

    fn mul(&self, other: &Self) -> Self {
        let prod = (u64::from(self.0) * u64::from(other.0)) / u64::from(CONFIDENCE_ONE);
        Self(prod as u32)
    }
}

/// Default bound on stored minimal provenance monomials per node.
pub const DEFAULT_MAX_PROVENANCE_MONOMIALS: usize = 8;

/// Minimal antichain provenance semiring tracking *why* a cell is reachable.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WhyProvenance {
    /// Minimal sets of incidence IDs witnessing reachability (sorted by size, then lexicographically).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub monomials: Vec<BTreeSet<Id>>,
    /// Hard cap on kept minimal monomials.
    pub max_monomials: usize,
    /// True if additional alternative witnesses were discarded at `max_monomials`.
    pub truncated: bool,
}

impl WhyProvenance {
    /// Returns a provenance value witnessing a single incidence ID.
    #[must_use]
    pub fn witness(incidence_id: Id) -> Self {
        Self {
            monomials: vec![BTreeSet::from([incidence_id])],
            max_monomials: DEFAULT_MAX_PROVENANCE_MONOMIALS,
            truncated: false,
        }
    }

    fn normalize(mut list: Vec<BTreeSet<Id>>, max_monomials: usize, mut truncated: bool) -> Self {
        list.sort_by(|a, b| a.len().cmp(&b.len()).then_with(|| a.cmp(b)));
        list.dedup();
        let mut minimal: Vec<BTreeSet<Id>> = Vec::new();
        for cand in list {
            if minimal.iter().any(|kept| kept.is_subset(&cand)) {
                continue;
            }
            minimal.push(cand);
        }
        let cap = max_monomials.max(1);
        if minimal.len() > cap {
            minimal.truncate(cap);
            truncated = true;
        }
        Self {
            monomials: minimal,
            max_monomials: cap,
            truncated,
        }
    }
}

impl Semiring for WhyProvenance {
    fn zero() -> Self {
        Self {
            monomials: Vec::new(),
            max_monomials: DEFAULT_MAX_PROVENANCE_MONOMIALS,
            truncated: false,
        }
    }

    fn one() -> Self {
        Self {
            monomials: vec![BTreeSet::new()],
            max_monomials: DEFAULT_MAX_PROVENANCE_MONOMIALS,
            truncated: false,
        }
    }

    fn add(&self, other: &Self) -> Self {
        let mut combined = self.monomials.clone();
        combined.extend(other.monomials.iter().cloned());
        let cap = self.max_monomials.max(other.max_monomials);
        Self::normalize(combined, cap, self.truncated || other.truncated)
    }

    fn mul(&self, other: &Self) -> Self {
        if self.monomials.is_empty() || other.monomials.is_empty() {
            return Self::zero();
        }
        let mut product = Vec::new();
        for a in &self.monomials {
            for b in &other.monomials {
                let mut merged = a.clone();
                merged.extend(b.iter().cloned());
                product.push(merged);
            }
        }
        let cap = self.max_monomials.max(other.max_monomials);
        Self::normalize(product, cap, self.truncated || other.truncated)
    }
}

/// Input parameters for bounded semiring algebraic path solving.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SemiringPathInput {
    /// Owning space identifier.
    pub space_id: Id,
    /// Seed cells initialized to `S::one()`.
    pub seed_cell_ids: Vec<Id>,
    /// Optional allowed relation types; empty allows all relations.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub relation_types: Vec<String>,
    /// Traversal direction.
    pub direction: TraversalDirection,
    /// Maximum BFS depth for bounded subgraph extraction.
    pub max_depth: usize,
    /// Maximum cells admitted into the bounded subgraph.
    pub max_cells: usize,
}

/// Output report for bounded semiring algebraic path solving.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SemiringPathReport<S> {
    /// Converged or bounded algebraic path value per reachable cell.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub values: BTreeMap<Id, S>,
    /// Number of relaxation passes executed.
    pub iterations: usize,
    /// True if relaxation reached a fixpoint before the iteration bound.
    pub converged: bool,
    /// True if subgraph admission hit `max_cells` or `max_depth`.
    pub truncated: bool,
    /// Structured diagnostics describing bounds encountered.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub obstructions: Vec<String>,
}

fn edge_step(edge: &Incidence, current: &Id, direction: TraversalDirection) -> Option<Id> {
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

type BoundedEdges = (Vec<(Id, Id, Incidence)>, bool);

fn collect_bounded_edges<R: SpaceReader>(
    reader: &R,
    input: &SemiringPathInput,
) -> Result<BoundedEdges> {
    let mut visited = BTreeSet::new();
    let mut queue = VecDeque::new();
    for seed in &input.seed_cell_ids {
        if visited.insert(seed.clone()) {
            queue.push_back((seed.clone(), 0usize));
        }
    }
    let mut truncated = false;
    let mut edges_out = Vec::new();
    while let Some((curr, depth)) = queue.pop_front() {
        if depth >= input.max_depth {
            truncated = true;
            continue;
        }
        let edges = reader.incident_edges(
            &input.space_id,
            &curr,
            input.direction,
            &input.relation_types,
        )?;
        for edge in edges {
            let Some(next) = edge_step(&edge, &curr, input.direction) else {
                continue;
            };
            if next == curr {
                continue;
            }
            if !visited.contains(&next) && visited.len() < input.max_cells {
                visited.insert(next.clone());
                queue.push_back((next.clone(), depth + 1));
            } else if !visited.contains(&next) {
                truncated = true;
                continue;
            }
            edges_out.push((curr.clone(), next, edge));
        }
    }
    edges_out.sort_by(|a, b| {
        a.0.cmp(&b.0)
            .then_with(|| a.1.cmp(&b.1))
            .then_with(|| a.2.id.cmp(&b.2.id))
    });
    Ok((edges_out, truncated))
}

/// Solves a bounded algebraic path problem over any closed [`Semiring`].
pub fn solve_semiring_paths_in<R, S, F>(
    reader: &R,
    input: &SemiringPathInput,
    edge_weight: F,
) -> Result<SemiringPathReport<S>>
where
    R: SpaceReader,
    S: Semiring,
    F: Fn(&Incidence) -> S,
{
    let (edges, truncated) = collect_bounded_edges(reader, input)?;
    let mut values: BTreeMap<Id, S> = BTreeMap::new();
    for seed in &input.seed_cell_ids {
        values.insert(seed.clone(), S::one());
    }
    let max_iters = input.max_cells.clamp(1, 64);
    let mut iterations = 0usize;
    let mut converged = false;
    while iterations < max_iters {
        let mut changed = false;
        for (src, dst, edge) in &edges {
            let Some(src_val) = values.get(src).cloned() else {
                continue;
            };
            let cand = src_val.mul(&edge_weight(edge));
            let prev = values.get(dst).cloned().unwrap_or_else(S::zero);
            let next = prev.add(&cand);
            if next != prev {
                values.insert(dst.clone(), next);
                changed = true;
            }
        }
        iterations += 1;
        if !changed {
            converged = true;
            break;
        }
    }
    let mut obstructions = Vec::new();
    if truncated {
        obstructions.push("semiring_subgraph_truncated".to_owned());
    }
    if !converged {
        obstructions.push("semiring_iteration_limit_reached".to_owned());
    }
    Ok(SemiringPathReport {
        values,
        iterations,
        converged,
        truncated,
        obstructions,
    })
}
