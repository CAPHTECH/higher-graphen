//! Tropical max-plus scheduling, Karp maximum cycle mean, and DAG critical path.
//!
//! Provides [`MaxPlusWeight`] for the `(max, +)` semiring alongside
//! [`super::TropicalWeight`] (`(min, +)`), exact rational Karp maximum cycle
//! mean eigenvalue and bottleneck cycle witness extraction
//! ([`karp_max_cycle_mean`]), and DAG critical path / float / sensitivity
//! analysis ([`solve_dag_critical_path`]).

#[path = "tropical_dag.rs"]
mod dag;

pub use dag::{
    solve_dag_critical_path, BottleneckSensitivity, DagCriticalPathReport, EdgeSchedule,
    NodeSchedule,
};

use super::semiring::Semiring;
use higher_graphen_core::{CoreError, Id, Result};
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

/// Max-plus `(max, +)` semiring weight for longest paths and scheduling (`None` = `-∞`).
///
/// The [`Semiring`] implementation uses `i64::saturating_add` for multiplication to
/// satisfy the infallible trait signature (matching [`super::TropicalWeight`]).
/// Because signed saturation is non-associative at integer boundaries (for example,
/// `(i64::MAX ⊗ 1) ⊗ (-1) = i64::MAX - 1` while `i64::MAX ⊗ (1 ⊗ (-1)) = i64::MAX`),
/// the semiring laws hold **exactly on bounded inputs** whose intermediate sums stay
/// within `[i64::MIN, i64::MAX]`. Use [`Self::checked_mul`] when overflow must be
/// rejected instead of saturated.
///
/// This is a scalar tuple newtype with no named object fields (matching
/// [`super::TropicalWeight`]), so `#[serde(deny_unknown_fields)]` does not apply.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
pub struct MaxPlusWeight(pub Option<i64>);

impl MaxPlusWeight {
    /// Returns the `-∞` absorbing additive identity.
    #[must_use]
    pub const fn neg_inf() -> Self {
        Self(None)
    }

    /// Returns a finite max-plus weight.
    #[must_use]
    pub const fn finite(value: i64) -> Self {
        Self(Some(value))
    }

    /// Returns the underlying finite value, or `None` for `-∞`.
    #[must_use]
    pub const fn value(self) -> Option<i64> {
        self.0
    }

    /// Returns `true` when this weight represents `-∞`.
    #[must_use]
    pub const fn is_neg_inf(self) -> bool {
        self.0.is_none()
    }

    /// Exact max-plus multiplication (`+`) that rejects signed `i64` overflow
    /// instead of saturating.
    ///
    /// Returns `Ok(Self(None))` whenever either operand is `-∞`, and returns
    /// `Err(CoreError::MalformedField { field: "weight", .. })` if `a + b`
    /// overflows `[i64::MIN, i64::MAX]`.
    pub fn checked_mul(self, other: Self) -> Result<Self> {
        match (self.0, other.0) {
            (Some(a), Some(b)) => a
                .checked_add(b)
                .map(|sum| Self(Some(sum)))
                .ok_or_else(|| tropical_error("weight", "overflow in max-plus multiplication")),
            _ => Ok(Self(None)),
        }
    }
}

impl Semiring for MaxPlusWeight {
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
            (Some(a), Some(b)) => Self(Some(a.max(b))),
        }
    }

    fn mul(&self, other: &Self) -> Self {
        match (self.0, other.0) {
            (Some(a), Some(b)) => Self(Some(a.saturating_add(b))),
            _ => Self(None),
        }
    }
}

/// Exact reduced rational number `numerator / denominator` with `denominator > 0`.
///
/// Fields are private and deserialization routes through [`Self::new`], so every
/// reachable value is canonically reduced with a strictly positive denominator.
/// Consequently `Eq` agrees with `Ord::cmp(..) == Ordering::Equal` everywhere.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct RationalMean {
    /// Reduced numerator (`weight_sum`).
    numerator: i128,
    /// Reduced positive denominator (`edge_count > 0`).
    denominator: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawRationalMean {
    numerator: i128,
    denominator: u64,
}

impl<'de> Deserialize<'de> for RationalMean {
    fn deserialize<D>(deserializer: D) -> std::result::Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let raw = RawRationalMean::deserialize(deserializer)?;
        Self::new(raw.numerator, raw.denominator).map_err(serde::de::Error::custom)
    }
}

impl RationalMean {
    /// Constructs a reduced rational number, rejecting a zero denominator.
    pub fn new(numerator: i128, denominator: u64) -> Result<Self> {
        if denominator == 0 {
            return Err(tropical_error(
                "denominator",
                "rational mean denominator must be strictly positive",
            ));
        }
        let g = gcd_u128(numerator.unsigned_abs(), u128::from(denominator));
        let red_num = numerator / (g as i128);
        let red_den = (u128::from(denominator) / g) as u64;
        Ok(Self {
            numerator: red_num,
            denominator: red_den,
        })
    }

    /// Returns the canonically reduced numerator.
    #[must_use]
    pub const fn numerator(self) -> i128 {
        self.numerator
    }

    /// Returns the canonically reduced strictly positive denominator.
    #[must_use]
    pub const fn denominator(self) -> u64 {
        self.denominator
    }

    /// Returns the floating-point approximation of this exact rational mean.
    #[must_use]
    pub fn as_f64(self) -> f64 {
        (self.numerator as f64) / (self.denominator as f64)
    }

    /// Compares two rational means exactly without floating-point rounding.
    #[must_use]
    pub fn cmp_exact(&self, other: &Self) -> Ordering {
        let lhs = self.numerator.checked_mul(i128::from(other.denominator));
        let rhs = other.numerator.checked_mul(i128::from(self.denominator));
        match (lhs, rhs) {
            (Some(a), Some(b)) => a.cmp(&b),
            _ => cmp_ratio_overflow_safe(
                self.numerator,
                u128::from(self.denominator),
                other.numerator,
                u128::from(other.denominator),
            ),
        }
    }
}

impl Ord for RationalMean {
    fn cmp(&self, other: &Self) -> Ordering {
        self.cmp_exact(other)
    }
}

impl PartialOrd for RationalMean {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Directed edge with an exact integer weight.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WeightedDirectedEdge {
    /// Stable edge identifier.
    pub id: Id,
    /// Source node identifier.
    pub from: Id,
    /// Target node identifier.
    pub to: Id,
    /// Exact integer edge weight (positive, zero, or negative).
    pub weight: i64,
}

impl WeightedDirectedEdge {
    /// Creates a directed weighted edge.
    #[must_use]
    pub fn new(id: Id, from: Id, to: Id, weight: i64) -> Self {
        Self {
            id,
            from,
            to,
            weight,
        }
    }
}

/// Finite directed weighted graph for tropical eigenvalue and DAG scheduling queries.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DirectedWeightedGraph {
    /// Declared node identifiers (must be unique).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub node_ids: Vec<Id>,
    /// Directed weighted edges referencing declared nodes (edge IDs must be unique).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub edges: Vec<WeightedDirectedEdge>,
}

impl DirectedWeightedGraph {
    /// Creates a directed weighted graph from node identifiers and edges.
    #[must_use]
    pub fn new(
        node_ids: impl IntoIterator<Item = Id>,
        edges: impl IntoIterator<Item = WeightedDirectedEdge>,
    ) -> Self {
        Self {
            node_ids: node_ids.into_iter().collect(),
            edges: edges.into_iter().collect(),
        }
    }
}

/// Simple directed cycle witnessing a tropical maximum cycle mean.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CycleWitness {
    /// Ordered node identifiers around the cycle (rotated to start at the minimum ID).
    pub node_ids: Vec<Id>,
    /// Ordered edge identifiers traversing `node_ids[i] -> node_ids[(i + 1) % len]`.
    pub edge_ids: Vec<Id>,
    /// Exact sum of edge weights along the cycle.
    pub total_weight: i128,
    /// Number of edges in the cycle.
    pub edge_count: u64,
    /// Exact reduced cycle mean `total_weight / edge_count`.
    pub mean: RationalMean,
}

/// Per-component maximum cycle mean result for one non-trivial strongly connected component.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SccCycleMeanSummary {
    /// Sorted node identifiers belonging to this strongly connected component.
    pub component_node_ids: BTreeSet<Id>,
    /// Exact maximum cycle mean within this component.
    pub lambda_max: RationalMean,
    /// Canonical simple cycle witnessing `lambda_max` in this component.
    pub witness_cycle: CycleWitness,
}

/// Deterministic report produced by [`karp_max_cycle_mean`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KarpMaxCycleMeanReport {
    /// Exact global tropical eigenvalue `λ_max`, or `None` when the graph is acyclic.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lambda_max: Option<RationalMean>,
    /// Floating-point approximation of `lambda_max`, or `None` when acyclic.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lambda_max_f64: Option<f64>,
    /// True when the graph contains at least one directed cycle (including self-loops).
    pub has_cycle: bool,
    /// Canonical simple cycle achieving global `lambda_max`, or `None` when acyclic.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bottleneck_cycle: Option<CycleWitness>,
    /// Per-component summaries sorted deterministically by component node set.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub component_results: Vec<SccCycleMeanSummary>,
    /// Nodes that do not belong to any cycle (trivial SCCs without self-loops).
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub acyclic_node_ids: BTreeSet<Id>,
}

/// Validated, sorted adjacency representation of a [`DirectedWeightedGraph`].
pub(crate) struct ValidatedGraph {
    pub(crate) nodes: Vec<Id>,
    pub(crate) edges: Vec<ValidatedEdge>,
    pub(crate) outgoing: Vec<Vec<usize>>,
    pub(crate) incoming: Vec<Vec<usize>>,
}

#[derive(Clone, Copy)]
pub(crate) struct ValidatedEdge {
    pub(crate) edge_index: usize,
    pub(crate) from: usize,
    pub(crate) to: usize,
    pub(crate) weight: i64,
}

impl ValidatedGraph {
    pub(crate) fn edge_id<'a>(
        &self,
        original_idx: usize,
        graph: &'a DirectedWeightedGraph,
    ) -> &'a Id {
        &graph.edges[original_idx].id
    }
}

pub(crate) fn tropical_error(field: &str, reason: impl Into<String>) -> CoreError {
    CoreError::MalformedField {
        field: field.to_owned(),
        reason: reason.into(),
    }
}

pub(crate) fn validate_graph(graph: &DirectedWeightedGraph) -> Result<ValidatedGraph> {
    let node_map = build_node_map(&graph.node_ids)?;
    let nodes: Vec<Id> = node_map.keys().cloned().collect();
    let mut edges = validate_edges(graph, &node_map)?;
    edges.sort_by(|a, b| {
        a.from
            .cmp(&b.from)
            .then_with(|| a.to.cmp(&b.to))
            .then_with(|| {
                graph.edges[a.edge_index]
                    .id
                    .cmp(&graph.edges[b.edge_index].id)
            })
    });
    let mut outgoing = vec![Vec::new(); nodes.len()];
    let mut incoming = vec![Vec::new(); nodes.len()];
    for (idx, edge) in edges.iter().enumerate() {
        outgoing[edge.from].push(idx);
        incoming[edge.to].push(idx);
    }
    Ok(ValidatedGraph {
        nodes,
        edges,
        outgoing,
        incoming,
    })
}

fn build_node_map(node_ids: &[Id]) -> Result<BTreeMap<Id, usize>> {
    let mut seen = BTreeSet::new();
    for id in node_ids {
        if !seen.insert(id.clone()) {
            return Err(tropical_error(
                "node_ids",
                format!("duplicate node identifier {id}"),
            ));
        }
    }
    Ok(seen
        .into_iter()
        .enumerate()
        .map(|(idx, id)| (id, idx))
        .collect())
}

fn validate_edges(
    graph: &DirectedWeightedGraph,
    node_map: &BTreeMap<Id, usize>,
) -> Result<Vec<ValidatedEdge>> {
    let mut seen_edges = BTreeSet::new();
    let mut result = Vec::with_capacity(graph.edges.len());
    for (edge_index, edge) in graph.edges.iter().enumerate() {
        if !seen_edges.insert(edge.id.clone()) {
            return Err(tropical_error(
                "edges.id",
                format!("duplicate edge identifier {}", edge.id),
            ));
        }
        let from = *node_map
            .get(&edge.from)
            .ok_or_else(|| tropical_error("edges.from", format!("unknown node {}", edge.from)))?;
        let to = *node_map
            .get(&edge.to)
            .ok_or_else(|| tropical_error("edges.to", format!("unknown node {}", edge.to)))?;
        result.push(ValidatedEdge {
            edge_index,
            from,
            to,
            weight: edge.weight,
        });
    }
    Ok(result)
}

fn gcd_u128(mut a: u128, mut b: u128) -> u128 {
    while b != 0 {
        let r = a % b;
        a = b;
        b = r;
    }
    a.max(1)
}

fn cmp_ratio_overflow_safe(a_num: i128, a_den: u128, b_num: i128, b_den: u128) -> Ordering {
    let a_neg = a_num < 0;
    let b_neg = b_num < 0;
    if a_neg != b_neg {
        return if a_neg {
            Ordering::Less
        } else {
            Ordering::Greater
        };
    }
    let mag_cmp = cmp_nonneg_ratio(a_num.unsigned_abs(), a_den, b_num.unsigned_abs(), b_den);
    if a_neg {
        mag_cmp.reverse()
    } else {
        mag_cmp
    }
}

fn cmp_nonneg_ratio(
    mut a_num: u128,
    mut a_den: u128,
    mut b_num: u128,
    mut b_den: u128,
) -> Ordering {
    loop {
        let qa = a_num / a_den;
        let qb = b_num / b_den;
        if qa != qb {
            return qa.cmp(&qb);
        }
        let ra = a_num % a_den;
        let rb = b_num % b_den;
        if ra == 0 && rb == 0 {
            return Ordering::Equal;
        }
        if ra == 0 {
            return Ordering::Less;
        }
        if rb == 0 {
            return Ordering::Greater;
        }
        let next_a_num = b_den;
        let next_a_den = rb;
        let next_b_num = a_den;
        let next_b_den = ra;
        a_num = next_a_num;
        a_den = next_a_den;
        b_num = next_b_num;
        b_den = next_b_den;
    }
}

/// Computes the exact tropical max-plus eigenvalue `λ_max` and bottleneck cycle
/// witness via Karp's algorithm across all strongly connected components.
///
/// Acyclic and empty graphs return `Ok` with `has_cycle: false` and `None`
/// eigenvalue fields. Disconnected graphs are decomposed into SCCs and the
/// global maximum across all non-trivial components is reported.
pub fn karp_max_cycle_mean(graph: &DirectedWeightedGraph) -> Result<KarpMaxCycleMeanReport> {
    let validated = validate_graph(graph)?;
    let sccs = tarjan_sccs(&validated);
    let mut component_results = Vec::new();
    let mut acyclic_node_ids = BTreeSet::new();
    for scc in sccs {
        if is_cyclic_scc(&validated, &scc) {
            component_results.push(solve_scc_karp(&validated, graph, &scc)?);
        } else {
            for node_idx in scc {
                acyclic_node_ids.insert(validated.nodes[node_idx].clone());
            }
        }
    }
    component_results.sort_by(|a, b| a.component_node_ids.cmp(&b.component_node_ids));
    let best = select_best_component(&component_results);
    Ok(KarpMaxCycleMeanReport {
        lambda_max: best.map(|s| s.lambda_max),
        lambda_max_f64: best.map(|s| s.lambda_max.as_f64()),
        has_cycle: best.is_some(),
        bottleneck_cycle: best.map(|s| s.witness_cycle.clone()),
        component_results,
        acyclic_node_ids,
    })
}

fn is_cyclic_scc(vg: &ValidatedGraph, scc: &[usize]) -> bool {
    if scc.len() > 1 {
        return true;
    }
    let Some(&node) = scc.first() else {
        return false;
    };
    vg.outgoing[node].iter().any(|&e| vg.edges[e].to == node)
}

fn select_best_component(results: &[SccCycleMeanSummary]) -> Option<&SccCycleMeanSummary> {
    let mut best: Option<&SccCycleMeanSummary> = None;
    for item in results {
        let replace = match best {
            None => true,
            Some(prev) => match item.lambda_max.cmp(&prev.lambda_max) {
                Ordering::Greater => true,
                Ordering::Less => false,
                Ordering::Equal => {
                    (&item.witness_cycle.edge_ids, &item.witness_cycle.node_ids)
                        < (&prev.witness_cycle.edge_ids, &prev.witness_cycle.node_ids)
                }
            },
        };
        if replace {
            best = Some(item);
        }
    }
    best
}

struct TarjanState {
    next_index: usize,
    indices: Vec<Option<usize>>,
    lowlink: Vec<usize>,
    on_stack: Vec<bool>,
    stack: Vec<usize>,
    call_stack: Vec<(usize, usize)>,
    sccs: Vec<Vec<usize>>,
}

fn tarjan_sccs(vg: &ValidatedGraph) -> Vec<Vec<usize>> {
    let n = vg.nodes.len();
    let mut st = TarjanState {
        next_index: 0,
        indices: vec![None; n],
        lowlink: vec![0; n],
        on_stack: vec![false; n],
        stack: Vec::new(),
        call_stack: Vec::new(),
        sccs: Vec::new(),
    };
    for start in 0..n {
        if st.indices[start].is_none() {
            tarjan_visit(vg, start, &mut st);
        }
    }
    st.sccs
}

fn tarjan_visit(vg: &ValidatedGraph, start: usize, st: &mut TarjanState) {
    push_tarjan_node(start, st);
    while let Some((u, edge_pos)) = st.call_stack.last_mut() {
        let u = *u;
        if *edge_pos < vg.outgoing[u].len() {
            let v = vg.edges[vg.outgoing[u][*edge_pos]].to;
            *edge_pos += 1;
            if st.indices[v].is_none() {
                push_tarjan_node(v, st);
            } else if st.on_stack[v] {
                if let Some(v_idx) = st.indices[v] {
                    st.lowlink[u] = st.lowlink[u].min(v_idx);
                }
            }
            continue;
        }
        st.call_stack.pop();
        if let Some(&(parent, _)) = st.call_stack.last() {
            st.lowlink[parent] = st.lowlink[parent].min(st.lowlink[u]);
        }
        if st.indices[u] == Some(st.lowlink[u]) {
            pop_scc_component(u, st);
        }
    }
}

fn push_tarjan_node(node: usize, st: &mut TarjanState) {
    let idx = st.next_index;
    st.next_index += 1;
    st.indices[node] = Some(idx);
    st.lowlink[node] = idx;
    st.on_stack[node] = true;
    st.stack.push(node);
    st.call_stack.push((node, 0));
}

fn pop_scc_component(root: usize, st: &mut TarjanState) {
    let mut comp = Vec::new();
    while let Some(w) = st.stack.pop() {
        st.on_stack[w] = false;
        comp.push(w);
        if w == root {
            break;
        }
    }
    comp.sort_unstable();
    st.sccs.push(comp);
}

struct KarpTable {
    n: usize,
    dist: Vec<Vec<Option<i128>>>,
    parent: Vec<Vec<Option<(usize, usize)>>>,
}

fn solve_scc_karp(
    vg: &ValidatedGraph,
    graph: &DirectedWeightedGraph,
    scc: &[usize],
) -> Result<SccCycleMeanSummary> {
    let n = scc.len();
    let mut local_of = BTreeMap::new();
    for (local, &global) in scc.iter().enumerate() {
        local_of.insert(global, local);
    }
    let scc_edges = collect_scc_edges(vg, scc, &local_of);
    let table = build_karp_table(n, &scc_edges)?;
    let (best_v, lambda_max) = select_karp_extremum(&table)?;
    let witness_cycle = extract_karp_cycle(vg, graph, scc, &table, best_v)?;
    let component_node_ids = scc.iter().map(|&g| vg.nodes[g].clone()).collect();
    Ok(SccCycleMeanSummary {
        component_node_ids,
        lambda_max,
        witness_cycle,
    })
}

fn collect_scc_edges(
    vg: &ValidatedGraph,
    scc: &[usize],
    local_of: &BTreeMap<usize, usize>,
) -> Vec<(usize, usize, usize, i64)> {
    let mut out = Vec::new();
    for (u_local, &u_global) in scc.iter().enumerate() {
        for &e_idx in &vg.outgoing[u_global] {
            let e = vg.edges[e_idx];
            if let Some(&v_local) = local_of.get(&e.to) {
                out.push((u_local, v_local, e_idx, e.weight));
            }
        }
    }
    out
}

fn build_karp_table(n: usize, edges: &[(usize, usize, usize, i64)]) -> Result<KarpTable> {
    let mut dist = vec![vec![None; n]; n + 1];
    let mut parent = vec![vec![None; n]; n + 1];
    dist[0][0] = Some(0);
    for step in 0..n {
        relax_karp_step(step, edges, &mut dist, &mut parent)?;
    }
    Ok(KarpTable { n, dist, parent })
}

fn relax_karp_step(
    step: usize,
    edges: &[(usize, usize, usize, i64)],
    dist: &mut [Vec<Option<i128>>],
    parent: &mut [Vec<Option<(usize, usize)>>],
) -> Result<()> {
    for &(u, v, e_idx, weight) in edges {
        let Some(du) = dist[step][u] else {
            continue;
        };
        let cand = du
            .checked_add(i128::from(weight))
            .ok_or_else(|| tropical_error("weight", "overflow during Karp DP relaxation"))?;
        let better = match dist[step + 1][v] {
            None => true,
            Some(prev) => cand > prev,
        };
        if better {
            dist[step + 1][v] = Some(cand);
            parent[step + 1][v] = Some((u, e_idx));
        }
    }
    Ok(())
}

fn select_karp_extremum(table: &KarpTable) -> Result<(usize, RationalMean)> {
    let n = table.n;
    let mut best: Option<(usize, RationalMean)> = None;
    for v in 0..n {
        let Some(dn) = table.dist[n][v] else {
            continue;
        };
        let Some(min_ratio) = min_karp_ratio_for_vertex(table, v, dn)? else {
            continue;
        };
        let replace = match best {
            None => true,
            Some((_, prev)) => min_ratio > prev,
        };
        if replace {
            best = Some((v, min_ratio));
        }
    }
    best.ok_or_else(|| tropical_error("graph", "cyclic SCC produced no finite Karp walk"))
}

fn min_karp_ratio_for_vertex(
    table: &KarpTable,
    v: usize,
    dn: i128,
) -> Result<Option<RationalMean>> {
    let n = table.n;
    let mut min_ratio: Option<RationalMean> = None;
    for (k, row) in table.dist.iter().enumerate().take(n) {
        let Some(dk) = row[v] else {
            continue;
        };
        let diff = dn
            .checked_sub(dk)
            .ok_or_else(|| tropical_error("weight", "overflow computing Karp ratio numerator"))?;
        let ratio = RationalMean::new(diff, (n - k) as u64)?;
        let replace = match min_ratio {
            None => true,
            Some(prev) => ratio < prev,
        };
        if replace {
            min_ratio = Some(ratio);
        }
    }
    Ok(min_ratio)
}

fn extract_karp_cycle(
    vg: &ValidatedGraph,
    graph: &DirectedWeightedGraph,
    scc: &[usize],
    table: &KarpTable,
    end_v: usize,
) -> Result<CycleWitness> {
    let mut trace_nodes = Vec::with_capacity(table.n + 1);
    let mut trace_edges = Vec::with_capacity(table.n);
    let mut cur = end_v;
    let mut first_seen: BTreeMap<usize, usize> = BTreeMap::new();
    trace_nodes.push(cur);
    first_seen.insert(cur, 0);
    for step in (1..=table.n).rev() {
        let (prev, e_idx) = table.parent[step][cur].ok_or_else(|| {
            tropical_error("graph", "missing predecessor during cycle extraction")
        })?;
        trace_edges.push(e_idx);
        if let Some(&pos) = first_seen.get(&prev) {
            return build_canonical_cycle(vg, graph, scc, &trace_nodes[pos..], &trace_edges[pos..]);
        }
        first_seen.insert(prev, trace_nodes.len());
        trace_nodes.push(prev);
        cur = prev;
    }
    Err(tropical_error(
        "graph",
        "Karp walk of length n did not repeat a vertex",
    ))
}

fn build_canonical_cycle(
    vg: &ValidatedGraph,
    graph: &DirectedWeightedGraph,
    scc: &[usize],
    rev_nodes: &[usize],
    rev_edges: &[usize],
) -> Result<CycleWitness> {
    let mut nodes: Vec<Id> = rev_nodes[..1]
        .iter()
        .chain(rev_nodes[1..].iter().rev())
        .map(|&l| vg.nodes[scc[l]].clone())
        .collect();
    let mut edges: Vec<usize> = rev_edges.iter().rev().copied().collect();
    let min_pos = nodes
        .iter()
        .enumerate()
        .min_by(|a, b| a.1.cmp(b.1))
        .map(|(idx, _)| idx)
        .unwrap_or(0);
    nodes.rotate_left(min_pos);
    edges.rotate_left(min_pos);
    let mut total_weight = 0i128;
    let mut edge_ids = Vec::with_capacity(edges.len());
    for e_idx in edges {
        let ve = vg.edges[e_idx];
        total_weight = total_weight
            .checked_add(i128::from(ve.weight))
            .ok_or_else(|| tropical_error("weight", "overflow summing witness cycle weight"))?;
        edge_ids.push(vg.edge_id(ve.edge_index, graph).clone());
    }
    let edge_count = edge_ids.len() as u64;
    let mean = RationalMean::new(total_weight, edge_count)?;
    Ok(CycleWitness {
        node_ids: nodes,
        edge_ids,
        total_weight,
        edge_count,
        mean,
    })
}
