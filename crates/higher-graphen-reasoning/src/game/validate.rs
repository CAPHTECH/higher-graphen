//! Structural validation for lifted [`StrategyGraph`] 2-complexes.

use super::model::{
    bad_field, checked_product, DeviationEdge, DeviationSquare, StrategyGraph,
    MAX_LIFTED_GRAPH_BYTES,
};
use higher_graphen_core::{Id, Result};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

const INTEGRABILITY_EPS: f64 = 8.0 * f64::EPSILON;

fn edge_err(reason: impl Into<String>) -> higher_graphen_core::CoreError {
    bad_field("game.graph.edges", reason)
}

fn face_err(reason: impl Into<String>) -> higher_graphen_core::CoreError {
    bad_field("game.graph.faces", reason)
}

/// Verifies that lifting a game with strategy dimensions `dims` and `player_ids`
/// stays within [`MAX_LIFTED_GRAPH_BYTES`] before allocating 0-, 1-, or 2-cells.
///
/// Includes fixed struct sizes, profile tuple heap storage, generated profile/edge/face
/// identifier strings, repeated cloned `player_id` string payloads, and the
/// construction-time edge-lookup `BTreeMap` estimate.
pub(crate) fn check_lifted_graph_budget(dims: &[usize], player_ids: &[Id]) -> Result<()> {
    let profiles = checked_product(dims)?;
    let edges = expected_edge_count(dims)?;
    let faces = expected_face_count(dims)?;
    let p_bytes = estimate_profile_bytes(dims, profiles)?;
    let e_bytes = estimate_edge_bytes(dims, player_ids, profiles, edges)?;
    let f_bytes = estimate_face_bytes(dims.len(), profiles, faces)?;
    let total = p_bytes
        .checked_add(e_bytes)
        .and_then(|v| v.checked_add(f_bytes))
        .ok_or_else(budget_overflow)?;
    if total > MAX_LIFTED_GRAPH_BYTES {
        return Err(bad_field(
            "game.dimensions",
            format!(
                "lifted strategy graph exceeds allocation limit of {MAX_LIFTED_GRAPH_BYTES} bytes"
            ),
        ));
    }
    Ok(())
}

fn budget_overflow() -> higher_graphen_core::CoreError {
    bad_field(
        "game.dimensions",
        "lifted strategy graph allocation overflow",
    )
}

fn max_decimal_len(count: usize) -> usize {
    let mut n = count.saturating_sub(1);
    let mut digits = 1usize;
    while n >= 10 {
        n /= 10;
        digits += 1;
    }
    digits
}

fn estimate_profile_bytes(dims: &[usize], profiles: usize) -> Result<usize> {
    let id_digits = dims.iter().try_fold(
        8usize.saturating_add(dims.len().saturating_sub(1)),
        |acc, &d| {
            acc.checked_add(max_decimal_len(d))
                .ok_or_else(budget_overflow)
        },
    )?;
    let tuple_bytes = dims
        .len()
        .checked_mul(std::mem::size_of::<usize>())
        .ok_or_else(budget_overflow)?;
    let per_profile = (std::mem::size_of::<Id>() + std::mem::size_of::<Vec<usize>>())
        .checked_add(tuple_bytes)
        .and_then(|v| v.checked_add(id_digits))
        .ok_or_else(budget_overflow)?;
    profiles
        .checked_mul(per_profile)
        .ok_or_else(budget_overflow)
}

fn estimate_edge_bytes(
    dims: &[usize],
    player_ids: &[Id],
    profiles: usize,
    edges: usize,
) -> Result<usize> {
    let edge_id_len = 8usize
        .checked_add(max_decimal_len(dims.len()))
        .and_then(|v| v.checked_add(2 * max_decimal_len(profiles)))
        .ok_or_else(budget_overflow)?;
    let lookup_per_edge =
        2 * (std::mem::size_of::<(usize, usize)>() + 2 * std::mem::size_of::<usize>());
    let per_edge = std::mem::size_of::<DeviationEdge>()
        .checked_add(edge_id_len)
        .and_then(|v| v.checked_add(lookup_per_edge))
        .ok_or_else(budget_overflow)?;
    let base_bytes = edges.checked_mul(per_edge).ok_or_else(budget_overflow)?;
    let pid_bytes = dims
        .iter()
        .zip(player_ids.iter())
        .try_fold(0usize, |acc, (&d, pid)| {
            let e_p = player_edge_count(profiles, d)?;
            let b = e_p
                .checked_mul(pid.as_str().len())
                .ok_or_else(budget_overflow)?;
            acc.checked_add(b).ok_or_else(budget_overflow)
        })?;
    base_bytes
        .checked_add(pid_bytes)
        .ok_or_else(budget_overflow)
}

fn estimate_face_bytes(num_players: usize, profiles: usize, faces: usize) -> Result<usize> {
    let face_id_len = 10usize
        .checked_add(2 * max_decimal_len(num_players))
        .and_then(|v| v.checked_add(4 * max_decimal_len(profiles)))
        .ok_or_else(budget_overflow)?;
    let per_face = (std::mem::size_of::<DeviationSquare>()
        + 4 * std::mem::size_of::<(usize, i8)>())
    .checked_add(face_id_len)
    .ok_or_else(budget_overflow)?;
    faces.checked_mul(per_face).ok_or_else(budget_overflow)
}

fn player_edge_count(total_profiles: usize, dim: usize) -> Result<usize> {
    let pairs = dim
        .checked_mul(dim.saturating_sub(1))
        .map(|v| v / 2)
        .ok_or_else(budget_overflow)?;
    (total_profiles / dim)
        .checked_mul(pairs)
        .ok_or_else(budget_overflow)
}

/// Validates all lifted normal-form game invariants on a [`StrategyGraph`].
///
/// Ensures unique 0-cell IDs, canonically sorted complete Cartesian product of
/// strategy profiles, unique oriented single-player deviation 1-cells with
/// bijective player IDs and integrable fixed-opponent deltas, and unique
/// canonically oriented 2-player deviation squares.
pub(crate) fn validate_strategy_graph(graph: &StrategyGraph) -> Result<()> {
    let dims = validate_profiles(graph)?;
    validate_edges(graph, &dims)?;
    validate_delta_integrability(graph, &dims)?;
    validate_faces(graph, &dims)?;
    Ok(())
}

fn validate_profiles(graph: &StrategyGraph) -> Result<Vec<usize>> {
    if graph.num_players == 0 {
        return Err(bad_field(
            "game.graph.num_players",
            "num_players must be greater than zero",
        ));
    }
    if graph.profile_ids.is_empty() || graph.profile_ids.len() != graph.profiles.len() {
        return Err(bad_field(
            "game.graph.profiles",
            "profile_ids and profiles must be non-empty and equal length",
        ));
    }
    // Verify profile arity and canonical lexicographic order before allocating per-player sets.
    for (idx, profile) in graph.profiles.iter().enumerate() {
        if profile.len() != graph.num_players {
            return Err(bad_field(
                "game.graph.profiles",
                format!(
                    "profile length {} must equal {}",
                    profile.len(),
                    graph.num_players
                ),
            ));
        }
        if idx > 0 && graph.profiles[idx - 1] >= *profile {
            return Err(bad_field(
                "game.graph.profiles",
                "profiles must be strictly sorted in lexicographic order",
            ));
        }
    }
    let mut seen_ids = BTreeSet::new();
    for pid in &graph.profile_ids {
        if !seen_ids.insert(pid) {
            return Err(bad_field(
                "game.graph.profile_ids",
                format!("duplicate profile identifier {pid}"),
            ));
        }
    }
    let mut strategy_sets: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); graph.num_players];
    for profile in &graph.profiles {
        for (p, &s) in profile.iter().enumerate() {
            strategy_sets[p].insert(s);
        }
    }
    verify_contiguous_product(&strategy_sets, graph.profiles.len())
}

fn verify_contiguous_product(
    strategy_sets: &[BTreeSet<usize>],
    profile_len: usize,
) -> Result<Vec<usize>> {
    let mut dims = Vec::with_capacity(strategy_sets.len());
    for (p, set) in strategy_sets.iter().enumerate() {
        let len = set.len();
        let contiguous = len > 0 && set.iter().copied().eq(0..len);
        if !contiguous {
            return Err(bad_field(
                "game.graph.profiles",
                format!("player {p} strategies must form contiguous range 0..{len}"),
            ));
        }
        dims.push(len);
    }
    let expected = checked_product(&dims)?;
    if profile_len != expected {
        return Err(bad_field(
            "game.graph.profiles",
            format!(
                "expected complete Cartesian product of {expected} profiles, got {profile_len}"
            ),
        ));
    }
    Ok(dims)
}

fn validate_edges(graph: &StrategyGraph, dims: &[usize]) -> Result<()> {
    let mut seen_ids = BTreeSet::new();
    let mut lookup = BTreeSet::new();
    let mut player_ids = BTreeMap::new();
    let mut idx_by_pid = BTreeMap::new();
    for edge in &graph.edges {
        if !seen_ids.insert(&edge.edge_id) {
            return Err(edge_err(format!(
                "duplicate edge identifier {}",
                edge.edge_id
            )));
        }
        validate_single_edge(graph, edge, &mut player_ids, &mut idx_by_pid)?;
        if !lookup.insert((edge.from_idx, edge.to_idx)) {
            return Err(edge_err(format!(
                "duplicate edge ({} -> {})",
                edge.from_idx, edge.to_idx
            )));
        }
    }
    let expected = expected_edge_count(dims)?;
    if graph.edges.len() != expected {
        return Err(edge_err(format!(
            "expected {expected} unilateral deviation edges, got {}",
            graph.edges.len()
        )));
    }
    Ok(())
}

fn validate_single_edge(
    graph: &StrategyGraph,
    edge: &DeviationEdge,
    player_ids: &mut BTreeMap<usize, Id>,
    idx_by_pid: &mut BTreeMap<Id, usize>,
) -> Result<()> {
    let nv = graph.profiles.len();
    if edge.from_idx >= nv || edge.to_idx >= nv || edge.from_idx == edge.to_idx {
        return Err(edge_err(format!(
            "invalid endpoints on edge {}",
            edge.edge_id
        )));
    }
    if edge.player_idx >= graph.num_players {
        return Err(edge_err(format!(
            "player_idx out of bounds on edge {}",
            edge.edge_id
        )));
    }
    if !edge.payoff_delta.is_finite() {
        return Err(edge_err(format!(
            "non-finite payoff_delta on edge {}",
            edge.edge_id
        )));
    }
    check_bijective_player_id(edge, player_ids, idx_by_pid)?;
    validate_unilateral_change(
        &graph.profiles[edge.from_idx],
        &graph.profiles[edge.to_idx],
        edge,
    )
}

fn check_bijective_player_id(
    edge: &DeviationEdge,
    player_ids: &mut BTreeMap<usize, Id>,
    idx_by_pid: &mut BTreeMap<Id, usize>,
) -> Result<()> {
    let existing = player_ids
        .entry(edge.player_idx)
        .or_insert_with(|| edge.player_id.clone());
    if existing != &edge.player_id {
        return Err(edge_err(format!(
            "inconsistent player_id for player {}",
            edge.player_idx
        )));
    }
    let existing_idx = *idx_by_pid
        .entry(edge.player_id.clone())
        .or_insert(edge.player_idx);
    if existing_idx != edge.player_idx {
        return Err(edge_err(format!(
            "player_id {} reused across players {existing_idx} and {}",
            edge.player_id, edge.player_idx
        )));
    }
    Ok(())
}

/// Checks single-player integrability per fixed-opponent fiber:
/// 1. Validates ordinal acyclicity over zero-delta-contracted classes via Kahn's algorithm.
/// 2. Checks every non-adjacent edge `(i -> j)` against the local adjacent step
///    `du(i -> i + 1) + du(i + 1 -> j) == du(i -> j)` without reference-edge scaling.
fn validate_delta_integrability(graph: &StrategyGraph, dims: &[usize]) -> Result<()> {
    let mut edges_by_player: Vec<Vec<usize>> = vec![Vec::new(); graph.num_players];
    for (ei, edge) in graph.edges.iter().enumerate() {
        edges_by_player[edge.player_idx].push(ei);
    }
    let mut strides = vec![1usize; dims.len()];
    for i in (0..dims.len().saturating_sub(1)).rev() {
        strides[i] = strides[i + 1] * dims[i + 1];
    }
    for (player_idx, &dim) in dims.iter().enumerate() {
        if dim >= 2 {
            validate_fiber_acyclicity(graph, &edges_by_player[player_idx])?;
            validate_local_chain(graph, &edges_by_player[player_idx], strides[player_idx])?;
        }
    }
    Ok(())
}

fn validate_local_chain(
    graph: &StrategyGraph,
    edge_indices: &[usize],
    stride: usize,
) -> Result<()> {
    let deltas: BTreeMap<(usize, usize), f64> = edge_indices
        .iter()
        .map(|&ei| {
            let e = &graph.edges[ei];
            ((e.from_idx, e.to_idx), e.payoff_delta)
        })
        .collect();
    for &ei in edge_indices {
        let e = &graph.edges[ei];
        let mid = e.from_idx + stride;
        if mid >= e.to_idx {
            continue;
        }
        let Some(&d_step) = deltas.get(&(e.from_idx, mid)) else {
            continue;
        };
        let Some(&d_tail) = deltas.get(&(mid, e.to_idx)) else {
            continue;
        };
        check_triangle_sum(d_step, d_tail, e.payoff_delta, &e.edge_id)?;
    }
    Ok(())
}

fn validate_fiber_acyclicity(graph: &StrategyGraph, edge_indices: &[usize]) -> Result<()> {
    let nv = graph.profiles.len();
    let mut uf = contract_zero_delta_subset(nv, graph, edge_indices);
    let mut out_adj: Vec<Vec<usize>> = vec![Vec::new(); nv];
    let mut indeg = vec![0usize; nv];
    for &ei in edge_indices {
        let edge = &graph.edges[ei];
        if edge.payoff_delta == 0.0 {
            continue;
        }
        let (a, b) = (uf.find(edge.from_idx), uf.find(edge.to_idx));
        if a == b {
            return Err(edge_err(format!(
                "non-integrable unilateral preference cycle on edge {}",
                edge.edge_id
            )));
        }
        let (src, dst) = if edge.payoff_delta > 0.0 {
            (a, b)
        } else {
            (b, a)
        };
        out_adj[src].push(dst);
        indeg[dst] += 1;
    }
    if !kahn_acyclic(&mut uf, &out_adj, &mut indeg) {
        return Err(edge_err("non-integrable unilateral preference cycle"));
    }
    Ok(())
}

fn kahn_acyclic(uf: &mut UnionFind, out_adj: &[Vec<usize>], indeg: &mut [usize]) -> bool {
    let mut queue = VecDeque::new();
    let mut num_reps = 0usize;
    for (v, &deg) in indeg.iter().enumerate() {
        if uf.find(v) == v {
            num_reps += 1;
            if deg == 0 {
                queue.push_back(v);
            }
        }
    }
    let mut visited = 0usize;
    while let Some(u) = queue.pop_front() {
        visited += 1;
        for &v in &out_adj[u] {
            indeg[v] -= 1;
            if indeg[v] == 0 {
                queue.push_back(v);
            }
        }
    }
    visited == num_reps
}

struct UnionFind {
    parent: Vec<usize>,
}

impl UnionFind {
    fn new(n: usize) -> Self {
        Self {
            parent: (0..n).collect(),
        }
    }

    fn find(&mut self, mut x: usize) -> usize {
        while self.parent[x] != x {
            self.parent[x] = self.parent[self.parent[x]];
            x = self.parent[x];
        }
        x
    }

    fn union(&mut self, a: usize, b: usize) {
        let (ra, rb) = (self.find(a), self.find(b));
        if ra < rb {
            self.parent[rb] = ra;
        } else if rb < ra {
            self.parent[ra] = rb;
        }
    }
}

fn contract_zero_delta_subset(
    nv: usize,
    graph: &StrategyGraph,
    edge_indices: &[usize],
) -> UnionFind {
    let mut uf = UnionFind::new(nv);
    for &ei in edge_indices {
        let edge = &graph.edges[ei];
        if edge.payoff_delta == 0.0 {
            uf.union(edge.from_idx, edge.to_idx);
        }
    }
    uf
}

fn check_triangle_sum(d12: f64, d23: f64, d13: f64, edge_id: &Id) -> Result<()> {
    let err = ((d13 - d12) - d23).abs();
    if !err.is_finite() || err > exact_integrability_tol(d12, d23, d13) {
        return Err(edge_err(format!(
            "non-integrable unilateral payoff deltas on edge {edge_id}"
        )));
    }
    Ok(())
}

pub(crate) fn connected_components(nv: usize, graph: &StrategyGraph) -> Vec<Vec<usize>> {
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); nv];
    for edge in &graph.edges {
        adj[edge.from_idx].push(edge.to_idx);
        adj[edge.to_idx].push(edge.from_idx);
    }
    let mut visited = vec![false; nv];
    let mut components = Vec::new();
    for start in 0..nv {
        if !visited[start] {
            components.push(collect_component(start, &adj, &mut visited));
        }
    }
    components
}

fn collect_component(start: usize, adj: &[Vec<usize>], visited: &mut [bool]) -> Vec<usize> {
    let mut queue = VecDeque::from([start]);
    let mut members = Vec::new();
    visited[start] = true;
    while let Some(u) = queue.pop_front() {
        members.push(u);
        for &v in &adj[u] {
            if !visited[v] {
                visited[v] = true;
                queue.push_back(v);
            }
        }
    }
    members
}

/// Overflow-safe machine-precision rounding allowance for triangle/potential checks.
pub(crate) fn exact_integrability_tol(a: f64, b: f64, d: f64) -> f64 {
    (a.abs() * INTEGRABILITY_EPS) + (b.abs() * INTEGRABILITY_EPS) + (d.abs() * INTEGRABILITY_EPS)
}

/// Reconstructs exact physical potentials `(raw, zero_mean)` from original
/// `payoff_delta` values after contracting exact zero-delta components so zero-delta
/// ties are bit-identical regardless of BFS discovery or edge ordering.
///
/// Returns `None` for non-exact (cyclic/harmonic) games or on non-finite sums.
pub(crate) fn try_exact_potentials(graph: &StrategyGraph) -> Option<(Vec<f64>, Vec<f64>)> {
    let nv = graph.profile_ids.len();
    let mut uf = UnionFind::new(nv);
    for edge in &graph.edges {
        if edge.payoff_delta == 0.0 {
            uf.union(edge.from_idx, edge.to_idx);
        }
    }
    let adj = build_quotient_adj(nv, graph, &mut uf)?;
    let mut phi_cls = vec![0.0; nv];
    let mut visited = vec![false; nv];
    for start in 0..nv {
        if uf.find(start) == start
            && !visited[start]
            && !bfs_exact_component(start, &adj, &mut visited, &mut phi_cls)
        {
            return None;
        }
    }
    let phi: Vec<f64> = (0..nv).map(|i| phi_cls[uf.find(i)]).collect();
    verify_exact_edges(graph, &phi)?;
    let zm = checked_zero_mean(&phi)?;
    Some((phi, zm))
}

fn build_quotient_adj(
    nv: usize,
    graph: &StrategyGraph,
    uf: &mut UnionFind,
) -> Option<Vec<Vec<(usize, f64)>>> {
    let mut adj: Vec<Vec<(usize, f64)>> = vec![Vec::new(); nv];
    for edge in &graph.edges {
        if edge.payoff_delta == 0.0 {
            continue;
        }
        let (u, v) = (uf.find(edge.from_idx), uf.find(edge.to_idx));
        if u == v {
            return None;
        }
        adj[u].push((v, edge.payoff_delta));
        adj[v].push((u, -edge.payoff_delta));
    }
    for list in &mut adj {
        list.sort_by_key(|&(v, d)| (v, d.to_bits()));
        if list
            .windows(2)
            .any(|w| w[0].0 == w[1].0 && w[0].1 != w[1].1)
        {
            return None;
        }
    }
    Some(adj)
}

fn verify_exact_edges(graph: &StrategyGraph, phi: &[f64]) -> Option<()> {
    for edge in &graph.edges {
        let diff = phi[edge.to_idx] - phi[edge.from_idx];
        let err = (diff - edge.payoff_delta).abs();
        let tol = exact_integrability_tol(phi[edge.from_idx], phi[edge.to_idx], edge.payoff_delta);
        if !diff.is_finite() || !err.is_finite() || err > tol {
            return None;
        }
    }
    Some(())
}

fn checked_zero_mean(values: &[f64]) -> Option<Vec<f64>> {
    if values.is_empty() {
        return Some(Vec::new());
    }
    let mean = values.iter().sum::<f64>() / (values.len() as f64);
    if !mean.is_finite() {
        return None;
    }
    let out: Vec<f64> = values.iter().map(|&v| v - mean).collect();
    out.iter().all(|v| v.is_finite()).then_some(out)
}

fn bfs_exact_component(
    start: usize,
    adj: &[Vec<(usize, f64)>],
    visited: &mut [bool],
    phi: &mut [f64],
) -> bool {
    let mut queue = VecDeque::from([start]);
    visited[start] = true;
    while let Some(u) = queue.pop_front() {
        for &(v, delta) in &adj[u] {
            if visited[v] {
                continue;
            }
            let next = phi[u] + delta;
            if !next.is_finite() {
                return false;
            }
            visited[v] = true;
            phi[v] = next;
            queue.push_back(v);
        }
    }
    true
}

fn validate_unilateral_change(from: &[usize], to: &[usize], edge: &DeviationEdge) -> Result<()> {
    let p = edge.player_idx;
    if from[p] >= to[p] {
        return Err(edge_err(format!(
            "edge {} must orient from smaller to larger strategy",
            edge.edge_id
        )));
    }
    for (idx, (&a, &b)) in from.iter().zip(to.iter()).enumerate() {
        if idx != p && a != b {
            return Err(edge_err(format!(
                "edge {} changes more than one player strategy",
                edge.edge_id
            )));
        }
    }
    Ok(())
}

fn pair_count(d: usize) -> Option<usize> {
    d.checked_mul(d.saturating_sub(1)).map(|v| v / 2)
}

fn expected_edge_count(dims: &[usize]) -> Result<usize> {
    let total = checked_product(dims)?;
    let err = || edge_err("edge count overflow");
    dims.iter().try_fold(0usize, |acc, &d| {
        let contrib = pair_count(d).and_then(|p| (total / d).checked_mul(p));
        acc.checked_add(contrib.ok_or_else(err)?).ok_or_else(err)
    })
}

fn validate_faces(graph: &StrategyGraph, dims: &[usize]) -> Result<()> {
    let mut seen_ids = BTreeSet::new();
    let mut seen_quads = BTreeSet::new();
    for face in &graph.faces {
        if !seen_ids.insert(&face.face_id) {
            return Err(face_err(format!(
                "duplicate face identifier {}",
                face.face_id
            )));
        }
        if !seen_quads.insert(validate_single_square(graph, face)?) {
            return Err(face_err(format!(
                "duplicate deviation square {}",
                face.face_id
            )));
        }
    }
    let expected = expected_face_count(dims)?;
    if graph.faces.len() != expected {
        return Err(face_err(format!(
            "expected {expected} deviation squares, got {}",
            graph.faces.len()
        )));
    }
    Ok(())
}

fn validate_single_square(
    graph: &StrategyGraph,
    face: &DeviationSquare,
) -> Result<(usize, usize, usize, usize)> {
    let (a, b) = (face.player_a_idx, face.player_b_idx);
    if a >= b || b >= graph.num_players {
        return Err(face_err(format!(
            "invalid player pair ({a}, {b}) on face {}",
            face.face_id
        )));
    }
    if face.boundary_edges.len() != 4
        || !face
            .boundary_edges
            .iter()
            .map(|&(_, s)| s)
            .eq([1, 1, -1, -1])
    {
        return Err(face_err(format!(
            "face {} must have 4 boundary edges with signs [1, 1, -1, -1]",
            face.face_id
        )));
    }
    let idxs: Vec<usize> = face.boundary_edges.iter().map(|&(ei, _)| ei).collect();
    check_square_geometry(graph, face, a, b, &idxs)
}

fn check_square_geometry(
    graph: &StrategyGraph,
    face: &DeviationSquare,
    a: usize,
    b: usize,
    idxs: &[usize],
) -> Result<(usize, usize, usize, usize)> {
    let get = |ei: usize| {
        graph
            .edges
            .get(ei)
            .ok_or_else(|| face_err(format!("face {} edge out of bounds", face.face_id)))
    };
    let (e0, e1, e2, e3) = (get(idxs[0])?, get(idxs[1])?, get(idxs[2])?, get(idxs[3])?);
    let players_ok =
        e0.player_idx == a && e2.player_idx == a && e1.player_idx == b && e3.player_idx == b;
    let corners_ok = e0.from_idx == e3.from_idx
        && e0.to_idx == e1.from_idx
        && e1.to_idx == e2.to_idx
        && e2.from_idx == e3.to_idx;
    if !players_ok || !corners_ok {
        return Err(face_err(format!(
            "face {} does not form a valid deviation square",
            face.face_id
        )));
    }
    Ok((e0.from_idx, e0.to_idx, e1.to_idx, e2.from_idx))
}

fn expected_face_count(dims: &[usize]) -> Result<usize> {
    let total = checked_product(dims)?;
    let mut sum = 0usize;
    for i in 0..dims.len() {
        for j in (i + 1)..dims.len() {
            sum = add_pair_face_count(sum, total, dims[i], dims[j])?;
        }
    }
    Ok(sum)
}

fn add_pair_face_count(sum: usize, total: usize, di: usize, dj: usize) -> Result<usize> {
    let overflow = || face_err("face count overflow");
    let pi = pair_count(di).ok_or_else(overflow)?;
    let pj = pair_count(dj).ok_or_else(overflow)?;
    let base = total / (di.checked_mul(dj).ok_or_else(overflow)?);
    let contrib = base
        .checked_mul(pi)
        .and_then(|v| v.checked_mul(pj))
        .ok_or_else(overflow)?;
    sum.checked_add(contrib).ok_or_else(overflow)
}
