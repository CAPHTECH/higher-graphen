//! Structural validation for lifted [`StrategyGraph`] 2-complexes.

use super::model::{
    bad_field, checked_product, DeviationEdge, DeviationSquare, StrategyGraph,
    MAX_LIFTED_GRAPH_BYTES,
};
use higher_graphen_core::{Id, Result};
use std::collections::{BTreeMap, BTreeSet};

const INTEGRABILITY_REL_TOL: f64 = 1e-9;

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
    let mut lookup = BTreeMap::new();
    let mut player_ids = BTreeMap::new();
    let mut idx_by_pid = BTreeMap::new();
    for (edge_idx, edge) in graph.edges.iter().enumerate() {
        if !seen_ids.insert(&edge.edge_id) {
            return Err(bad_field(
                "game.graph.edges",
                format!("duplicate edge identifier {}", edge.edge_id),
            ));
        }
        validate_single_edge(graph, edge, &mut player_ids, &mut idx_by_pid)?;
        if lookup
            .insert((edge.from_idx, edge.to_idx), edge_idx)
            .is_some()
        {
            return Err(bad_field(
                "game.graph.edges",
                format!("duplicate edge ({} -> {})", edge.from_idx, edge.to_idx),
            ));
        }
    }
    let expected = expected_edge_count(dims)?;
    if graph.edges.len() != expected {
        return Err(bad_field(
            "game.graph.edges",
            format!(
                "expected {expected} unilateral deviation edges, got {}",
                graph.edges.len()
            ),
        ));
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
        return Err(bad_field(
            "game.graph.edges",
            format!("invalid endpoints on edge {}", edge.edge_id),
        ));
    }
    if edge.player_idx >= graph.num_players {
        return Err(bad_field(
            "game.graph.edges",
            format!("player_idx out of bounds on edge {}", edge.edge_id),
        ));
    }
    if !edge.payoff_delta.is_finite() {
        return Err(bad_field(
            "game.graph.edges",
            format!("non-finite payoff_delta on edge {}", edge.edge_id),
        ));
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
    if let Some(existing) = player_ids.get(&edge.player_idx) {
        if existing != &edge.player_id {
            return Err(bad_field(
                "game.graph.edges",
                format!("inconsistent player_id for player {}", edge.player_idx),
            ));
        }
    } else {
        player_ids.insert(edge.player_idx, edge.player_id.clone());
    }
    if let Some(&existing_idx) = idx_by_pid.get(&edge.player_id) {
        if existing_idx != edge.player_idx {
            return Err(bad_field(
                "game.graph.edges",
                format!(
                    "player_id {} reused across players {existing_idx} and {}",
                    edge.player_id, edge.player_idx
                ),
            ));
        }
    } else {
        idx_by_pid.insert(edge.player_id.clone(), edge.player_idx);
    }
    Ok(())
}

/// Checks single-player integrability in `O(|E|)` via per-fixed-opponent fibers.
///
/// Using strategy `0` as the reference strategy in each fiber `(player, s_{-player})`,
/// reconstructs relative utilities `u(s) = du(0 -> s)` and verifies every edge
/// `(a -> b)` with `0 < a < b` satisfies `u(a) + du(a -> b) == u(b)` within tolerance.
fn validate_delta_integrability(graph: &StrategyGraph, dims: &[usize]) -> Result<()> {
    let mut edges_by_player: Vec<Vec<usize>> = vec![Vec::new(); graph.num_players];
    for (ei, edge) in graph.edges.iter().enumerate() {
        edges_by_player[edge.player_idx].push(ei);
    }
    let mut rel_u = vec![0.0_f64; graph.profiles.len()];
    for (player_idx, &dim) in dims.iter().enumerate() {
        if dim < 2 {
            continue;
        }
        validate_player_fibers(graph, player_idx, &edges_by_player[player_idx], &mut rel_u)?;
    }
    Ok(())
}

fn validate_player_fibers(
    graph: &StrategyGraph,
    player_idx: usize,
    edge_indices: &[usize],
    rel_u: &mut [f64],
) -> Result<()> {
    rel_u.fill(0.0);
    for &ei in edge_indices {
        let edge = &graph.edges[ei];
        if graph.profiles[edge.from_idx][player_idx] == 0 {
            rel_u[edge.to_idx] = edge.payoff_delta;
        }
    }
    for &ei in edge_indices {
        let edge = &graph.edges[ei];
        if graph.profiles[edge.from_idx][player_idx] > 0 {
            check_triangle_sum(
                rel_u[edge.from_idx],
                edge.payoff_delta,
                rel_u[edge.to_idx],
                &edge.edge_id,
            )?;
        }
    }
    Ok(())
}

fn check_triangle_sum(d12: f64, d23: f64, d13: f64, edge_id: &Id) -> Result<()> {
    let scale = d12.abs().max(d23.abs()).max(d13.abs());
    let err = (d12 + d23 - d13).abs();
    if err > INTEGRABILITY_REL_TOL * scale {
        return Err(bad_field(
            "game.graph.edges",
            format!("non-integrable unilateral payoff deltas on edge {edge_id}"),
        ));
    }
    Ok(())
}

fn validate_unilateral_change(from: &[usize], to: &[usize], edge: &DeviationEdge) -> Result<()> {
    let p = edge.player_idx;
    if from[p] >= to[p] {
        return Err(bad_field(
            "game.graph.edges",
            format!(
                "edge {} must orient from smaller to larger strategy",
                edge.edge_id
            ),
        ));
    }
    for (idx, (&a, &b)) in from.iter().zip(to.iter()).enumerate() {
        if idx != p && a != b {
            return Err(bad_field(
                "game.graph.edges",
                format!(
                    "edge {} changes more than one player strategy",
                    edge.edge_id
                ),
            ));
        }
    }
    Ok(())
}

fn expected_edge_count(dims: &[usize]) -> Result<usize> {
    let total = checked_product(dims)?;
    dims.iter().try_fold(0usize, |acc, &d| {
        let pairs = d.checked_mul(d.saturating_sub(1)).map(|v| v / 2);
        let contrib = pairs.and_then(|p| (total / d).checked_mul(p));
        acc.checked_add(
            contrib.ok_or_else(|| bad_field("game.graph.edges", "edge count overflow"))?,
        )
        .ok_or_else(|| bad_field("game.graph.edges", "edge count overflow"))
    })
}

fn validate_faces(graph: &StrategyGraph, dims: &[usize]) -> Result<()> {
    let mut seen_ids = BTreeSet::new();
    let mut seen_quads = BTreeSet::new();
    for face in &graph.faces {
        if !seen_ids.insert(&face.face_id) {
            return Err(bad_field(
                "game.graph.faces",
                format!("duplicate face identifier {}", face.face_id),
            ));
        }
        let quad = validate_single_square(graph, face)?;
        if !seen_quads.insert(quad) {
            return Err(bad_field(
                "game.graph.faces",
                format!("duplicate deviation square {}", face.face_id),
            ));
        }
    }
    let expected = expected_face_count(dims)?;
    if graph.faces.len() != expected {
        return Err(bad_field(
            "game.graph.faces",
            format!(
                "expected {expected} deviation squares, got {}",
                graph.faces.len()
            ),
        ));
    }
    Ok(())
}

fn validate_single_square(
    graph: &StrategyGraph,
    face: &DeviationSquare,
) -> Result<(usize, usize, usize, usize)> {
    let (a, b) = (face.player_a_idx, face.player_b_idx);
    if a >= b || b >= graph.num_players {
        return Err(bad_field(
            "game.graph.faces",
            format!("invalid player pair ({a}, {b}) on face {}", face.face_id),
        ));
    }
    if face.boundary_edges.len() != 4 {
        return Err(bad_field(
            "game.graph.faces",
            format!("face {} must have 4 boundary edges", face.face_id),
        ));
    }
    let signs: Vec<i8> = face.boundary_edges.iter().map(|&(_, s)| s).collect();
    if signs != [1, 1, -1, -1] {
        return Err(bad_field(
            "game.graph.faces",
            format!(
                "face {} must use orientation signs [1, 1, -1, -1]",
                face.face_id
            ),
        ));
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
        graph.edges.get(ei).ok_or_else(|| {
            bad_field(
                "game.graph.faces",
                format!("face {} edge out of bounds", face.face_id),
            )
        })
    };
    let (e0, e1, e2, e3) = (get(idxs[0])?, get(idxs[1])?, get(idxs[2])?, get(idxs[3])?);
    let players_ok =
        e0.player_idx == a && e2.player_idx == a && e1.player_idx == b && e3.player_idx == b;
    let corners_ok = e0.from_idx == e3.from_idx
        && e0.to_idx == e1.from_idx
        && e1.to_idx == e2.to_idx
        && e2.from_idx == e3.to_idx;
    if !players_ok || !corners_ok {
        return Err(bad_field(
            "game.graph.faces",
            format!(
                "face {} does not form a valid deviation square",
                face.face_id
            ),
        ));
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
    let overflow = || bad_field("game.graph.faces", "face count overflow");
    let pi = di
        .checked_mul(di.saturating_sub(1))
        .map(|v| v / 2)
        .ok_or_else(overflow)?;
    let pj = dj
        .checked_mul(dj.saturating_sub(1))
        .map(|v| v / 2)
        .ok_or_else(overflow)?;
    let base = total / (di.checked_mul(dj).ok_or_else(overflow)?);
    let contrib = base
        .checked_mul(pi)
        .and_then(|v| v.checked_mul(pj))
        .ok_or_else(overflow)?;
    sum.checked_add(contrib).ok_or_else(overflow)
}
