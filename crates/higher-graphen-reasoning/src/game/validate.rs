//! Structural validation for lifted [`StrategyGraph`] 2-complexes.

use super::model::{bad_field, checked_product, DeviationEdge, DeviationSquare, StrategyGraph};
use higher_graphen_core::{Id, Result};
use std::collections::{BTreeMap, BTreeSet};

/// Validates all lifted normal-form game invariants on a [`StrategyGraph`].
///
/// Ensures unique 0-cell IDs, a complete contiguous Cartesian product of strategy
/// profiles, unique oriented single-player deviation 1-cells covering every
/// unilateral deviation, and unique canonically oriented 2-player deviation squares.
pub(crate) fn validate_strategy_graph(graph: &StrategyGraph) -> Result<()> {
    let dims = validate_profiles(graph)?;
    let (player_id_map, edge_lookup) = validate_edges(graph, &dims)?;
    validate_faces(graph, &dims, &edge_lookup)?;
    if player_id_map.len() > graph.num_players {
        return Err(bad_field(
            "game.graph.edges",
            "more distinct players referenced than num_players",
        ));
    }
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
    let mut seen_ids = BTreeSet::new();
    for pid in &graph.profile_ids {
        if !seen_ids.insert(pid) {
            return Err(bad_field(
                "game.graph.profile_ids",
                format!("duplicate profile identifier {pid}"),
            ));
        }
    }
    let mut seen_profiles = BTreeSet::new();
    let mut strategy_sets: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); graph.num_players];
    for profile in &graph.profiles {
        record_profile(
            profile,
            graph.num_players,
            &mut seen_profiles,
            &mut strategy_sets,
        )?;
    }
    verify_contiguous_product(&strategy_sets, graph.profiles.len())
}

fn record_profile<'a>(
    profile: &'a [usize],
    num_players: usize,
    seen: &mut BTreeSet<&'a [usize]>,
    strategy_sets: &mut [BTreeSet<usize>],
) -> Result<()> {
    if profile.len() != num_players {
        return Err(bad_field(
            "game.graph.profiles",
            format!("profile length {} must equal {num_players}", profile.len()),
        ));
    }
    if !seen.insert(profile) {
        return Err(bad_field(
            "game.graph.profiles",
            format!("duplicate strategy profile {profile:?}"),
        ));
    }
    for (p, &s) in profile.iter().enumerate() {
        strategy_sets[p].insert(s);
    }
    Ok(())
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

type EdgeValidation = (BTreeMap<usize, Id>, BTreeMap<(usize, usize), usize>);

fn validate_edges(graph: &StrategyGraph, dims: &[usize]) -> Result<EdgeValidation> {
    let mut seen_ids = BTreeSet::new();
    let mut lookup = BTreeMap::new();
    let mut player_ids = BTreeMap::new();
    for (edge_idx, edge) in graph.edges.iter().enumerate() {
        if !seen_ids.insert(&edge.edge_id) {
            return Err(bad_field(
                "game.graph.edges",
                format!("duplicate edge identifier {}", edge.edge_id),
            ));
        }
        validate_single_edge(graph, edge, &mut player_ids)?;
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
    Ok((player_ids, lookup))
}

fn validate_single_edge(
    graph: &StrategyGraph,
    edge: &DeviationEdge,
    player_ids: &mut BTreeMap<usize, Id>,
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
    check_consistent_player_id(edge, player_ids)?;
    validate_unilateral_change(
        &graph.profiles[edge.from_idx],
        &graph.profiles[edge.to_idx],
        edge,
    )
}

fn check_consistent_player_id(
    edge: &DeviationEdge,
    player_ids: &mut BTreeMap<usize, Id>,
) -> Result<()> {
    match player_ids.get(&edge.player_idx) {
        Some(existing) if existing != &edge.player_id => Err(bad_field(
            "game.graph.edges",
            format!("inconsistent player_id for player {}", edge.player_idx),
        )),
        Some(_) => Ok(()),
        None => {
            player_ids.insert(edge.player_idx, edge.player_id.clone());
            Ok(())
        }
    }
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

fn validate_faces(
    graph: &StrategyGraph,
    dims: &[usize],
    _lookup: &BTreeMap<(usize, usize), usize>,
) -> Result<()> {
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
