//! Z-sets (abelian group of signed multisets) and bilinear incremental graph maintenance.

use super::{SpacePatch, SpacePatchOp, SpaceReader};
use higher_graphen_core::{Id, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Signed multiset `K -> ℤ` with zero-weight entries automatically pruned.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ZSet<K: Ord + Clone> {
    entries: BTreeMap<K, i64>,
}

impl<K: Ord + Clone> Default for ZSet<K> {
    fn default() -> Self {
        Self::empty()
    }
}

impl<K: Ord + Clone> ZSet<K> {
    /// Returns an empty Z-set (additive identity `0`).
    #[must_use]
    pub fn empty() -> Self {
        Self {
            entries: BTreeMap::new(),
        }
    }

    /// Returns a singleton Z-set `{key ↦ weight}`.
    #[must_use]
    pub fn singleton(key: K, weight: i64) -> Self {
        let mut z = Self::empty();
        z.add_weight(key, weight);
        z
    }

    /// Builds a Z-set from weighted pairs, summing duplicates and pruning zeros.
    #[must_use]
    pub fn from_iter_weights(items: impl IntoIterator<Item = (K, i64)>) -> Self {
        let mut z = Self::empty();
        for (k, w) in items {
            z.add_weight(k, w);
        }
        z
    }

    /// Adds signed `delta` to `key`, removing the entry if its weight becomes zero.
    pub fn add_weight(&mut self, key: K, delta: i64) {
        if delta == 0 {
            return;
        }
        let next = self.entries.get(&key).copied().unwrap_or(0) + delta;
        if next == 0 {
            self.entries.remove(&key);
        } else {
            self.entries.insert(key, next);
        }
    }

    /// Returns the weight of `key` (`0` if absent).
    #[must_use]
    pub fn weight(&self, key: &K) -> i64 {
        self.entries.get(key).copied().unwrap_or(0)
    }

    /// Returns `true` when every element has zero weight.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Returns the number of non-zero keys in the support.
    #[must_use]
    pub fn distinct(&self) -> usize {
        self.entries.len()
    }

    /// Iterates over non-zero `(key, weight)` entries in deterministic key order.
    pub fn iter(&self) -> impl Iterator<Item = (&K, i64)> {
        self.entries.iter().map(|(k, &w)| (k, w))
    }

    /// Returns the support set of keys with non-zero weights.
    #[must_use]
    pub fn support(&self) -> BTreeSet<K> {
        self.entries.keys().cloned().collect()
    }

    /// Pointwise addition `self + other`.
    #[must_use]
    pub fn add(&self, other: &Self) -> Self {
        let mut out = self.clone();
        for (k, w) in other.iter() {
            out.add_weight(k.clone(), w);
        }
        out
    }

    /// Additive inverse `-self`.
    #[must_use]
    pub fn neg(&self) -> Self {
        Self::from_iter_weights(self.iter().map(|(k, w)| (k.clone(), -w)))
    }

    /// Pointwise subtraction `self - other`.
    #[must_use]
    pub fn sub(&self, other: &Self) -> Self {
        self.add(&other.neg())
    }

    /// Scalar multiplication `factor * self`.
    #[must_use]
    pub fn scale(&self, factor: i64) -> Self {
        if factor == 0 {
            return Self::empty();
        }
        Self::from_iter_weights(self.iter().map(|(k, w)| (k.clone(), w * factor)))
    }
}

/// Differential representation of a [`SpacePatch`] as Z-set deltas.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpacePatchZSetDelta {
    /// Signed cell presence delta (`+1` insert, `-1` delete).
    pub cell_delta: ZSet<Id>,
    /// Signed incidence presence delta keyed by `(from_cell_id, to_cell_id, relation_type)`.
    pub incidence_delta: ZSet<(Id, Id, String)>,
}

impl SpacePatch {
    /// Converts this patch into an algebraic [`SpacePatchZSetDelta`] relative to `before`.
    pub fn to_zset_delta<R: SpaceReader>(&self, before: &R) -> Result<SpacePatchZSetDelta> {
        let mut cell_delta = ZSet::empty();
        let mut incidence_delta = ZSet::empty();
        for op in &self.operations {
            match op {
                SpacePatchOp::UpsertCell { cell } => {
                    if before.get_cell(&cell.id)?.is_none() {
                        cell_delta.add_weight(cell.id.clone(), 1);
                    }
                }
                SpacePatchOp::RemoveCell { cell_id } => {
                    if before.get_cell(cell_id)?.is_some() {
                        cell_delta.add_weight(cell_id.clone(), -1);
                    }
                }
                SpacePatchOp::UpsertIncidence { incidence } => {
                    if let Some(prev) = before.get_incidence(&incidence.id)? {
                        incidence_delta.add_weight(
                            (prev.from_cell_id, prev.to_cell_id, prev.relation_type),
                            -1,
                        );
                    }
                    incidence_delta.add_weight(
                        (
                            incidence.from_cell_id.clone(),
                            incidence.to_cell_id.clone(),
                            incidence.relation_type.clone(),
                        ),
                        1,
                    );
                }
                SpacePatchOp::RemoveIncidence { incidence_id } => {
                    if let Some(prev) = before.get_incidence(incidence_id)? {
                        incidence_delta.add_weight(
                            (prev.from_cell_id, prev.to_cell_id, prev.relation_type),
                            -1,
                        );
                    }
                }
                SpacePatchOp::UpsertComplex { .. } | SpacePatchOp::RemoveComplex { .. } => {}
            }
        }
        Ok(SpacePatchZSetDelta {
            cell_delta,
            incidence_delta,
        })
    }
}

/// Incrementally maintained degree and exact 2-hop fan-in view updated via Z-set deltas.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IncrementalDegreeView {
    /// Net incoming edge multiplicity per cell.
    pub in_degree: BTreeMap<Id, i64>,
    /// Net outgoing edge multiplicity per cell.
    pub out_degree: BTreeMap<Id, i64>,
    /// Exact 2-hop incoming path count `∑_m adj_in[v][m] * in_degree[m]` per cell.
    pub two_hop_in_count: BTreeMap<Id, i64>,
    /// Incoming adjacency multiplicities (`to -> {from ↦ w}`).
    pub adj_in: BTreeMap<Id, ZSet<Id>>,
    /// Outgoing adjacency multiplicities (`from -> {to ↦ w}`).
    pub adj_out: BTreeMap<Id, ZSet<Id>>,
}

fn adjust_map(map: &mut BTreeMap<Id, i64>, key: &Id, delta: i64) {
    if delta == 0 {
        return;
    }
    let next = map.get(key).copied().unwrap_or(0) + delta;
    if next == 0 {
        map.remove(key);
    } else {
        map.insert(key.clone(), next);
    }
}

impl IncrementalDegreeView {
    /// Creates an empty incremental view.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Rebuilds the view from scratch over directed edges `(from, to, rel)`.
    #[must_use]
    pub fn from_edges(edges: impl IntoIterator<Item = (Id, Id, String)>) -> Self {
        let mut view = Self::new();
        let delta = SpacePatchZSetDelta {
            cell_delta: ZSet::empty(),
            incidence_delta: ZSet::from_iter_weights(edges.into_iter().map(|e| (e, 1))),
        };
        view.apply_delta(&delta);
        view
    }

    /// Applies `delta` incrementally using bilinear DBSP delta rules:
    /// `Δ(two_hop_in(v)) = ∑_m (Δadj_in[v][m] * in_deg[m] + adj_in[v][m] * Δin_deg[m] + Δadj_in[v][m] * Δin_deg[m])`.
    pub fn apply_delta(&mut self, delta: &SpacePatchZSetDelta) -> BTreeSet<Id> {
        let mut touched = BTreeSet::new();
        let mut d_in_deg: BTreeMap<Id, i64> = BTreeMap::new();
        for ((from, to, _rel), w) in delta.incidence_delta.iter() {
            touched.insert(from.clone());
            touched.insert(to.clone());
            // Term 1: Δadj_in[to][from] * old_in_deg[from]
            let old_in_from = self.in_degree.get(from).copied().unwrap_or(0);
            adjust_map(&mut self.two_hop_in_count, to, w * old_in_from);
            adjust_map(&mut d_in_deg, to, w);
            adjust_map(&mut self.out_degree, from, w);
            self.adj_out
                .entry(from.clone())
                .or_default()
                .add_weight(to.clone(), w);
            self.adj_in
                .entry(to.clone())
                .or_default()
                .add_weight(from.clone(), w);
        }
        // Apply Δin_deg and Term 2+3: new_adj_in[v][m] * Δin_deg[m]
        for (mid, dw) in d_in_deg {
            adjust_map(&mut self.in_degree, &mid, dw);
            if let Some(outs) = self.adj_out.get(&mid) {
                for (dst, edge_w) in outs.iter() {
                    adjust_map(&mut self.two_hop_in_count, dst, edge_w * dw);
                    touched.insert(dst.clone());
                }
            }
        }
        self.adj_in.retain(|_, s| !s.is_empty());
        self.adj_out.retain(|_, s| !s.is_empty());
        touched
    }
}
