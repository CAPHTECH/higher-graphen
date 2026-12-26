//! DAG critical path, slack/float, and exact bottleneck sensitivity analysis.

use super::{tropical_error, validate_graph, DirectedWeightedGraph, ValidatedGraph};
use higher_graphen_core::{Id, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Critical path schedule values for one node in a DAG.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NodeSchedule {
    /// Node identifier.
    pub node_id: Id,
    /// Earliest achievable time (`ES`) from source nodes (sources start at `0`).
    pub earliest_start: i64,
    /// Latest allowable time (`LF`) that does not increase the makespan.
    pub latest_finish: i64,
    /// Node total float (`LF - ES`), guaranteed non-negative.
    pub total_float: i64,
    /// True when `total_float == 0`.
    pub is_critical: bool,
}

/// Critical path schedule values for one directed weighted edge in a DAG.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EdgeSchedule {
    /// Edge identifier.
    pub edge_id: Id,
    /// Source node identifier.
    pub from: Id,
    /// Target node identifier.
    pub to: Id,
    /// Exact edge duration/weight.
    pub weight: i64,
    /// Earliest start time (`ES[from]`).
    pub earliest_start: i64,
    /// Earliest finish time (`ES[from] + weight`).
    pub earliest_finish: i64,
    /// Latest start time (`LF[to] - weight`).
    pub latest_start: i64,
    /// Latest finish time (`LF[to]`).
    pub latest_finish: i64,
    /// Total float (`latest_start - earliest_start`), guaranteed non-negative.
    pub total_float: i64,
    /// Free float (`ES[to] - earliest_finish`), guaranteed non-negative.
    pub free_float: i64,
    /// True when `total_float == 0`.
    pub is_critical: bool,
}

/// Sensitivity of the DAG makespan to perturbations on a single edge weight.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BottleneckSensitivity {
    /// Edge identifier.
    pub edge_id: Id,
    /// True when this edge has zero total float.
    pub is_critical: bool,
    /// Maximum positive increase that leaves the makespan unchanged (`== total_float`).
    pub max_delay_without_makespan_increase: i64,
    /// Change in makespan caused by increasing this edge's weight by `1` beyond its float (`1` if critical, `0` otherwise).
    pub increase_impact_per_unit: i64,
    /// True when every critical source-to-makespan path traverses this edge.
    pub is_sole_bottleneck: bool,
    /// Exact change in makespan from decreasing this edge's weight by `1` (`-1` if sole bottleneck, `0` otherwise).
    pub decrease_by_one_makespan_delta: i64,
}

/// Deterministic report produced by [`solve_dag_critical_path`].
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DagCriticalPathReport {
    /// Maximum earliest time across all nodes (`0` for an empty graph).
    pub makespan: i64,
    /// Deterministic topological ordering of all nodes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub topological_order: Vec<Id>,
    /// Per-node earliest/latest/float schedule keyed by node identifier.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub node_schedules: BTreeMap<Id, NodeSchedule>,
    /// Per-edge earliest/latest/float schedule keyed by edge identifier.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub edge_schedules: BTreeMap<Id, EdgeSchedule>,
    /// Node identifiers with zero total float.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub critical_node_ids: BTreeSet<Id>,
    /// Edge identifiers with zero total float.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub critical_edge_ids: BTreeSet<Id>,
    /// Per-edge bottleneck sensitivity report keyed by edge identifier.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub sensitivity: BTreeMap<Id, BottleneckSensitivity>,
}

/// Solves longest-path critical path scheduling, slack/float, and exact
/// bottleneck sensitivity on a directed acyclic graph.
///
/// Rejects cyclic graphs (including self-loops) with a structured
/// [`higher_graphen_core::CoreError::MalformedField`] error.
pub fn solve_dag_critical_path(graph: &DirectedWeightedGraph) -> Result<DagCriticalPathReport> {
    let vg = validate_graph(graph)?;
    let topo = topological_sort(&vg)?;
    let (earliest, makespan) = compute_earliest(&vg, &topo)?;
    let latest = compute_latest(&vg, &topo, makespan)?;
    let (node_schedules, critical_node_ids) = build_node_schedules(&vg, &earliest, &latest)?;
    let (edge_schedules, critical_edge_indices) =
        build_edge_schedules(&vg, graph, &earliest, &latest)?;
    let critical_edge_ids: BTreeSet<Id> = critical_edge_indices
        .iter()
        .map(|&idx| vg.edge_id(vg.edges[idx].edge_index, graph).clone())
        .collect();
    let sole_bottlenecks =
        find_sole_bottlenecks(&vg, &topo, &earliest, makespan, &critical_edge_indices);
    let sensitivity = build_sensitivity_map(&vg, graph, &edge_schedules, &sole_bottlenecks);
    let topological_order = topo.into_iter().map(|idx| vg.nodes[idx].clone()).collect();
    Ok(DagCriticalPathReport {
        makespan,
        topological_order,
        node_schedules,
        edge_schedules,
        critical_node_ids,
        critical_edge_ids,
        sensitivity,
    })
}

fn topological_sort(vg: &ValidatedGraph) -> Result<Vec<usize>> {
    let n = vg.nodes.len();
    let mut in_deg: Vec<usize> = vg.incoming.iter().map(Vec::len).collect();
    let mut ready: BTreeSet<usize> = (0..n).filter(|&i| in_deg[i] == 0).collect();
    let mut order = Vec::with_capacity(n);
    while let Some(u) = ready.pop_first() {
        order.push(u);
        for &e_idx in &vg.outgoing[u] {
            let v = vg.edges[e_idx].to;
            in_deg[v] -= 1;
            if in_deg[v] == 0 {
                ready.insert(v);
            }
        }
    }
    if order.len() != n {
        let cycle_nodes: Vec<String> = (0..n)
            .filter(|&i| in_deg[i] > 0)
            .map(|i| vg.nodes[i].to_string())
            .collect();
        return Err(tropical_error(
            "graph",
            format!(
                "graph contains a cycle involving nodes [{}]",
                cycle_nodes.join(", ")
            ),
        ));
    }
    Ok(order)
}

fn compute_earliest(vg: &ValidatedGraph, topo: &[usize]) -> Result<(Vec<i64>, i64)> {
    let mut es = vec![0i64; vg.nodes.len()];
    for &u in topo {
        if vg.incoming[u].is_empty() {
            es[u] = 0;
            continue;
        }
        let mut best: Option<i64> = None;
        for &e_idx in &vg.incoming[u] {
            let e = vg.edges[e_idx];
            let cand = es[e.from]
                .checked_add(e.weight)
                .ok_or_else(|| tropical_error("weight", "overflow computing earliest start"))?;
            best = Some(best.map_or(cand, |prev| prev.max(cand)));
        }
        if let Some(val) = best {
            es[u] = val;
        }
    }
    let makespan = es.iter().copied().max().unwrap_or(0);
    Ok((es, makespan))
}

fn compute_latest(vg: &ValidatedGraph, topo: &[usize], makespan: i64) -> Result<Vec<i64>> {
    let mut lf = vec![makespan; vg.nodes.len()];
    for &u in topo.iter().rev() {
        let mut best = makespan;
        for &e_idx in &vg.outgoing[u] {
            let e = vg.edges[e_idx];
            let cand = lf[e.to]
                .checked_sub(e.weight)
                .ok_or_else(|| tropical_error("weight", "overflow computing latest finish"))?;
            best = best.min(cand);
        }
        lf[u] = best;
    }
    Ok(lf)
}

fn build_node_schedules(
    vg: &ValidatedGraph,
    es: &[i64],
    lf: &[i64],
) -> Result<(BTreeMap<Id, NodeSchedule>, BTreeSet<Id>)> {
    let mut map = BTreeMap::new();
    let mut critical = BTreeSet::new();
    for (idx, node_id) in vg.nodes.iter().enumerate() {
        let total_float = lf[idx]
            .checked_sub(es[idx])
            .ok_or_else(|| tropical_error("weight", "overflow computing node total float"))?;
        let is_critical = total_float == 0;
        if is_critical {
            critical.insert(node_id.clone());
        }
        map.insert(
            node_id.clone(),
            NodeSchedule {
                node_id: node_id.clone(),
                earliest_start: es[idx],
                latest_finish: lf[idx],
                total_float,
                is_critical,
            },
        );
    }
    Ok((map, critical))
}

fn build_edge_schedules(
    vg: &ValidatedGraph,
    graph: &DirectedWeightedGraph,
    es: &[i64],
    lf: &[i64],
) -> Result<(BTreeMap<Id, EdgeSchedule>, Vec<usize>)> {
    let mut map = BTreeMap::new();
    let mut critical_indices = Vec::new();
    for (idx, e) in vg.edges.iter().enumerate() {
        let sched = make_edge_schedule(vg, graph, e.edge_index, e.from, e.to, e.weight, es, lf)?;
        if sched.is_critical {
            critical_indices.push(idx);
        }
        map.insert(sched.edge_id.clone(), sched);
    }
    Ok((map, critical_indices))
}

#[allow(clippy::too_many_arguments)]
fn make_edge_schedule(
    vg: &ValidatedGraph,
    graph: &DirectedWeightedGraph,
    original_idx: usize,
    from: usize,
    to: usize,
    weight: i64,
    es: &[i64],
    lf: &[i64],
) -> Result<EdgeSchedule> {
    let earliest_start = es[from];
    let earliest_finish = earliest_start
        .checked_add(weight)
        .ok_or_else(|| tropical_error("weight", "overflow computing edge earliest finish"))?;
    let latest_finish = lf[to];
    let latest_start = latest_finish
        .checked_sub(weight)
        .ok_or_else(|| tropical_error("weight", "overflow computing edge latest start"))?;
    let total_float = latest_start
        .checked_sub(earliest_start)
        .ok_or_else(|| tropical_error("weight", "overflow computing edge total float"))?;
    let free_float = es[to]
        .checked_sub(earliest_finish)
        .ok_or_else(|| tropical_error("weight", "overflow computing edge free float"))?;
    Ok(EdgeSchedule {
        edge_id: vg.edge_id(original_idx, graph).clone(),
        from: vg.nodes[from].clone(),
        to: vg.nodes[to].clone(),
        weight,
        earliest_start,
        earliest_finish,
        latest_start,
        latest_finish,
        total_float,
        free_float,
        is_critical: total_float == 0,
    })
}

fn build_sensitivity_map(
    vg: &ValidatedGraph,
    graph: &DirectedWeightedGraph,
    edge_schedules: &BTreeMap<Id, EdgeSchedule>,
    sole_bottlenecks: &BTreeSet<usize>,
) -> BTreeMap<Id, BottleneckSensitivity> {
    let mut map = BTreeMap::new();
    for (idx, e) in vg.edges.iter().enumerate() {
        let edge_id = vg.edge_id(e.edge_index, graph).clone();
        let is_critical = edge_schedules
            .get(&edge_id)
            .is_some_and(|sched| sched.is_critical);
        let max_delay = edge_schedules
            .get(&edge_id)
            .map_or(0, |sched| sched.total_float);
        let is_sole = sole_bottlenecks.contains(&idx);
        map.insert(
            edge_id.clone(),
            BottleneckSensitivity {
                edge_id,
                is_critical,
                max_delay_without_makespan_increase: max_delay,
                increase_impact_per_unit: i64::from(is_critical),
                is_sole_bottleneck: is_sole,
                decrease_by_one_makespan_delta: if is_sole { -1 } else { 0 },
            },
        );
    }
    map
}

/// Finds all critical edges that lie on every path from a source (`in_deg == 0`)
/// to a makespan-achieving node (`es[t] == makespan`) in the critical subgraph.
///
/// Uses a linear-time `S-T` bridge algorithm: pick one arbitrary critical
/// path `P = (S, v_1, ..., v_k, T)`, propagate earliest/latest reachable
/// indices on `P` along non-`P` edges, and mark bypassed intervals via a
/// difference array.
fn find_sole_bottlenecks(
    vg: &ValidatedGraph,
    topo: &[usize],
    es: &[i64],
    makespan: i64,
    critical_edge_indices: &[usize],
) -> BTreeSet<usize> {
    let n = vg.nodes.len();
    if n == 0 || critical_edge_indices.is_empty() {
        return BTreeSet::new();
    }
    let crit_edges = build_augmented_crit_edges(vg, es, makespan, critical_edge_indices);
    let source_v = n;
    let sink_v = n + 1;
    let path_edges = match extract_one_st_path(n + 2, source_v, sink_v, &crit_edges) {
        Some(p) => p,
        None => return BTreeSet::new(),
    };
    let k = path_edges.len();
    let path_edge_set: BTreeSet<usize> = path_edges.iter().map(|&(c_idx, _)| c_idx).collect();
    let aug_topo = build_augmented_topo(topo, source_v, sink_v);
    let (first, last) =
        compute_bypass_bounds(n + 2, &aug_topo, &path_edges, &crit_edges, &path_edge_set);
    let diff = mark_bypassed_intervals(k, &crit_edges, &path_edge_set, &first, &last);
    collect_unbypassed_edges(&diff, &path_edges, &crit_edges)
}

#[derive(Clone, Copy)]
struct AugEdge {
    from: usize,
    to: usize,
    orig_edge_idx: Option<usize>,
}

fn build_augmented_crit_edges(
    vg: &ValidatedGraph,
    es: &[i64],
    makespan: i64,
    critical_edge_indices: &[usize],
) -> Vec<AugEdge> {
    let n = vg.nodes.len();
    let source_v = n;
    let sink_v = n + 1;
    let mut edges = Vec::with_capacity(critical_edge_indices.len() + n);
    for (u, &es_u) in es.iter().enumerate().take(n) {
        if vg.incoming[u].is_empty() {
            edges.push(AugEdge {
                from: source_v,
                to: u,
                orig_edge_idx: None,
            });
        }
        if es_u == makespan {
            edges.push(AugEdge {
                from: u,
                to: sink_v,
                orig_edge_idx: None,
            });
        }
    }
    for &e_idx in critical_edge_indices {
        let e = vg.edges[e_idx];
        edges.push(AugEdge {
            from: e.from,
            to: e.to,
            orig_edge_idx: Some(e_idx),
        });
    }
    edges
}

fn build_augmented_topo(topo: &[usize], source_v: usize, sink_v: usize) -> Vec<usize> {
    let mut aug = Vec::with_capacity(topo.len() + 2);
    aug.push(source_v);
    aug.extend_from_slice(topo);
    aug.push(sink_v);
    aug
}

fn extract_one_st_path(
    num_nodes: usize,
    source_v: usize,
    sink_v: usize,
    edges: &[AugEdge],
) -> Option<Vec<(usize, usize)>> {
    let mut adj = vec![Vec::new(); num_nodes];
    for (c_idx, e) in edges.iter().enumerate() {
        adj[e.from].push((c_idx, e.to));
    }
    let mut prev: Vec<Option<(usize, usize)>> = vec![None; num_nodes];
    let mut visited = vec![false; num_nodes];
    let mut stack = vec![source_v];
    visited[source_v] = true;
    while let Some(u) = stack.pop() {
        if u == sink_v {
            break;
        }
        for &(c_idx, v) in &adj[u] {
            if !visited[v] {
                visited[v] = true;
                prev[v] = Some((c_idx, u));
                stack.push(v);
            }
        }
    }
    if !visited[sink_v] {
        return None;
    }
    let mut path = Vec::new();
    let mut cur = sink_v;
    while let Some((c_idx, p)) = prev[cur] {
        path.push((c_idx, cur));
        cur = p;
    }
    path.reverse();
    Some(path)
}

fn compute_bypass_bounds(
    num_nodes: usize,
    aug_topo: &[usize],
    path_edges: &[(usize, usize)],
    crit_edges: &[AugEdge],
    path_edge_set: &BTreeSet<usize>,
) -> (Vec<Option<usize>>, Vec<Option<usize>>) {
    let mut first = vec![None; num_nodes];
    let mut last = vec![None; num_nodes];
    let source_v = aug_topo[0];
    first[source_v] = Some(0);
    last[source_v] = Some(0);
    for (step, &(_, to_node)) in path_edges.iter().enumerate() {
        first[to_node] = Some(step + 1);
        last[to_node] = Some(step + 1);
    }
    let mut out_non_p = vec![Vec::new(); num_nodes];
    let mut in_non_p = vec![Vec::new(); num_nodes];
    for (c_idx, e) in crit_edges.iter().enumerate() {
        if !path_edge_set.contains(&c_idx) {
            out_non_p[e.from].push(e.to);
            in_non_p[e.to].push(e.from);
        }
    }
    propagate_min(aug_topo, &in_non_p, &mut first);
    propagate_max(aug_topo, &out_non_p, &mut last);
    (first, last)
}

fn propagate_min(aug_topo: &[usize], in_non_p: &[Vec<usize>], first: &mut [Option<usize>]) {
    for &u in aug_topo {
        let mut best = first[u];
        for &p in &in_non_p[u] {
            if let Some(fp) = first[p] {
                best = Some(best.map_or(fp, |cur| cur.min(fp)));
            }
        }
        first[u] = best;
    }
}

fn propagate_max(aug_topo: &[usize], out_non_p: &[Vec<usize>], last: &mut [Option<usize>]) {
    for &u in aug_topo.iter().rev() {
        let mut best = last[u];
        for &v in &out_non_p[u] {
            if let Some(lv) = last[v] {
                best = Some(best.map_or(lv, |cur| cur.max(lv)));
            }
        }
        last[u] = best;
    }
}

fn mark_bypassed_intervals(
    k: usize,
    crit_edges: &[AugEdge],
    path_edge_set: &BTreeSet<usize>,
    first: &[Option<usize>],
    last: &[Option<usize>],
) -> Vec<i64> {
    let mut diff = vec![0i64; k + 1];
    for (c_idx, e) in crit_edges.iter().enumerate() {
        if path_edge_set.contains(&c_idx) {
            continue;
        }
        if let (Some(l), Some(r)) = (first[e.from], last[e.to]) {
            if l < r {
                diff[l] += 1;
                diff[r] -= 1;
            }
        }
    }
    diff
}

fn collect_unbypassed_edges(
    diff: &[i64],
    path_edges: &[(usize, usize)],
    crit_edges: &[AugEdge],
) -> BTreeSet<usize> {
    let mut active = 0i64;
    let mut sole = BTreeSet::new();
    for (i, &(c_idx, _)) in path_edges.iter().enumerate() {
        active += diff[i];
        if active == 0 {
            if let Some(orig) = crit_edges[c_idx].orig_edge_idx {
                sole.insert(orig);
            }
        }
    }
    sole
}
