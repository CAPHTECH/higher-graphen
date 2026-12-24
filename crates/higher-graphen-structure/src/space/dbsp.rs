//! DBSP-style incremental relational algebra over [`ZSet`]s and bounded
//! incremental transitive closure supporting both insertions and deletions.

use super::zset::ZSet;
use higher_graphen_core::Id;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// Relational wrapper around a signed multiset [`ZSet<T>`].
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ZSetRelation<T: Ord + Clone> {
    inner: ZSet<T>,
}

impl<T: Ord + Clone> Default for ZSetRelation<T> {
    fn default() -> Self {
        Self::empty()
    }
}

impl<T: Ord + Clone> ZSetRelation<T> {
    /// Creates an empty relation.
    #[must_use]
    pub fn empty() -> Self {
        Self {
            inner: ZSet::empty(),
        }
    }

    /// Wraps an existing [`ZSet<T>`].
    #[must_use]
    pub fn from_zset(inner: ZSet<T>) -> Self {
        Self { inner }
    }

    /// Returns a reference to the backing [`ZSet<T>`].
    #[must_use]
    pub fn as_zset(&self) -> &ZSet<T> {
        &self.inner
    }

    /// Filters rows preserving signed multiplicities.
    #[must_use]
    pub fn filter<F>(&self, mut pred: F) -> Self
    where
        F: FnMut(&T) -> bool,
    {
        let items = self
            .inner
            .iter()
            .filter(|(row, _)| pred(row))
            .map(|(row, w)| (row.clone(), w));
        Self::from_zset(ZSet::from_iter_weights(items))
    }

    /// Maps rows summing multiplicities of collisions.
    #[must_use]
    pub fn map<U, F>(&self, mut f: F) -> ZSetRelation<U>
    where
        U: Ord + Clone,
        F: FnMut(&T) -> U,
    {
        let items = self.inner.iter().map(|(row, w)| (f(row), w));
        ZSetRelation::from_zset(ZSet::from_iter_weights(items))
    }
}

/// Computes exact equi-join `A ⋈ B` on keys extracted by `key_a` and `key_b`.
#[must_use]
pub fn equijoin<A, B, K, KA, KB>(a: &ZSet<A>, b: &ZSet<B>, key_a: KA, key_b: KB) -> ZSet<(A, B)>
where
    A: Ord + Clone,
    B: Ord + Clone,
    K: Ord,
    KA: Fn(&A) -> K,
    KB: Fn(&B) -> K,
{
    let mut b_index: BTreeMap<K, Vec<(&B, i64)>> = BTreeMap::new();
    for (row_b, wb) in b.iter() {
        b_index.entry(key_b(row_b)).or_default().push((row_b, wb));
    }
    let mut out = ZSet::empty();
    for (row_a, wa) in a.iter() {
        let ka = key_a(row_a);
        if let Some(matches) = b_index.get(&ka) {
            for (row_b, wb) in matches {
                out.add_weight((row_a.clone(), (*row_b).clone()), wa * (*wb));
            }
        }
    }
    out
}

/// Computes bilinear DBSP join delta:
/// `Δ(A ⋈ B) = (ΔA ⋈ B) + (A ⋈ ΔB) + (ΔA ⋈ ΔB)`.
#[must_use]
pub fn equijoin_delta<A, B, K, KA, KB>(
    a: &ZSet<A>,
    da: &ZSet<A>,
    b: &ZSet<B>,
    db: &ZSet<B>,
    key_a: KA,
    key_b: KB,
) -> ZSet<(A, B)>
where
    A: Ord + Clone,
    B: Ord + Clone,
    K: Ord,
    KA: Fn(&A) -> K,
    KB: Fn(&B) -> K,
{
    let t1 = equijoin(da, b, &key_a, &key_b);
    let t2 = equijoin(a, db, &key_a, &key_b);
    let t3 = equijoin(da, db, &key_a, &key_b);
    t1.add(&t2).add(&t3)
}

/// Bounded incremental transitive closure maintaining exact reachability across
/// both edge insertions and deletions via localized differential recomputation.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IncrementalTransitiveClosure {
    /// Maximum hop depth for bounded reachability.
    pub max_depth: usize,
    /// Current directed edge multiplicities `(from, to)`.
    pub edges: ZSet<(Id, Id)>,
    /// Maintained reachable pair counts `(from, to) -> hop_count_witness`.
    pub reach_counts: BTreeMap<(Id, Id), usize>,
}

impl IncrementalTransitiveClosure {
    /// Creates an empty incremental transitive closure bounded by `max_depth`.
    #[must_use]
    pub fn new(max_depth: usize) -> Self {
        Self {
            max_depth: max_depth.max(1),
            edges: ZSet::empty(),
            reach_counts: BTreeMap::new(),
        }
    }

    /// Rebuilds the closure from scratch over a list of directed edges.
    #[must_use]
    pub fn from_edges(max_depth: usize, edges: impl IntoIterator<Item = (Id, Id)>) -> Self {
        let mut tc = Self::new(max_depth);
        let delta = ZSet::from_iter_weights(edges.into_iter().map(|e| (e, 1)));
        tc.apply_edge_delta(&delta);
        tc
    }

    /// Returns `true` if `to` is reachable from `from` within `max_depth` hops.
    #[must_use]
    pub fn is_reachable(&self, from: &Id, to: &Id) -> bool {
        self.reach_counts.contains_key(&(from.clone(), to.clone()))
    }

    /// Lists all cells reachable from `from` in deterministic sorted order.
    #[must_use]
    pub fn reachable_from(&self, from: &Id) -> Vec<Id> {
        self.reach_counts
            .keys()
            .filter(|(src, _)| src == from)
            .map(|(_, dst)| dst.clone())
            .collect()
    }

    /// Applies signed edge `delta` and returns the set of `(from, to)` pairs whose
    /// reachability changed (newly added or removed).
    pub fn apply_edge_delta(&mut self, delta: &ZSet<(Id, Id)>) -> BTreeSet<(Id, Id)> {
        if delta.is_empty() {
            return BTreeSet::new();
        }
        let mut seeds = BTreeSet::new();
        for ((from, to), w) in delta.iter() {
            self.edges.add_weight((from.clone(), to.clone()), w);
            seeds.insert(from.clone());
            seeds.insert(to.clone());
        }
        let (fwd, rev) = self.build_adj();
        let affected_sources = collect_reverse_sources(&seeds, &rev, self.max_depth);
        let mut changed = BTreeSet::new();
        for src in affected_sources {
            let old_targets: BTreeSet<Id> = self
                .reach_counts
                .keys()
                .filter(|(s, _)| s == &src)
                .map(|(_, t)| t.clone())
                .collect();
            let new_targets = bfs_reachable(&src, &fwd, self.max_depth);
            for dst in old_targets
                .iter()
                .filter(|id| !new_targets.contains_key(*id))
            {
                self.reach_counts.remove(&(src.clone(), dst.clone()));
                changed.insert((src.clone(), dst.clone()));
            }
            for (dst, dist) in &new_targets {
                let prev = self.reach_counts.insert((src.clone(), dst.clone()), *dist);
                if prev.is_none() {
                    changed.insert((src.clone(), dst.clone()));
                }
            }
        }
        changed
    }

    fn build_adj(&self) -> (BTreeMap<Id, Vec<Id>>, BTreeMap<Id, Vec<Id>>) {
        let mut fwd: BTreeMap<Id, Vec<Id>> = BTreeMap::new();
        let mut rev: BTreeMap<Id, Vec<Id>> = BTreeMap::new();
        for ((from, to), w) in self.edges.iter() {
            if w > 0 {
                fwd.entry(from.clone()).or_default().push(to.clone());
                rev.entry(to.clone()).or_default().push(from.clone());
            }
        }
        (fwd, rev)
    }
}

fn collect_reverse_sources(
    seeds: &BTreeSet<Id>,
    rev: &BTreeMap<Id, Vec<Id>>,
    max_depth: usize,
) -> BTreeSet<Id> {
    let mut visited = seeds.clone();
    let mut queue: VecDeque<(Id, usize)> = seeds.iter().cloned().map(|s| (s, 0)).collect();
    while let Some((curr, depth)) = queue.pop_front() {
        if depth >= max_depth {
            continue;
        }
        if let Some(preds) = rev.get(&curr) {
            for p in preds {
                if visited.insert(p.clone()) {
                    queue.push_back((p.clone(), depth + 1));
                }
            }
        }
    }
    visited
}

fn bfs_reachable(src: &Id, fwd: &BTreeMap<Id, Vec<Id>>, max_depth: usize) -> BTreeMap<Id, usize> {
    let mut visited: BTreeMap<Id, usize> = BTreeMap::new();
    let mut queue: VecDeque<(Id, usize)> = VecDeque::from([(src.clone(), 0)]);
    while let Some((curr, depth)) = queue.pop_front() {
        if depth >= max_depth {
            continue;
        }
        if let Some(succs) = fwd.get(&curr) {
            for next in succs {
                if next != src && !visited.contains_key(next) {
                    visited.insert(next.clone(), depth + 1);
                    queue.push_back((next.clone(), depth + 1));
                }
            }
        }
    }
    visited
}
