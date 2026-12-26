//! Normal-form game model and 2-complex strategy-graph lifting.

use higher_graphen_core::{CoreError, Id, Result};
use higher_graphen_structure::space::{HodgeDecompositionInput, OrientedEdge, OrientedFace};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Upper bound on byte allocation for the flat profile payoff table (128 MiB).
pub const MAX_PROFILE_TABLE_BYTES: usize = 128 * 1024 * 1024;
/// Upper bound on estimated byte allocation for the lifted strategy 2-complex (128 MiB).
pub const MAX_LIFTED_GRAPH_BYTES: usize = 128 * 1024 * 1024;

/// Finite N-player normal-form game with lexicographically indexed payoffs.
///
/// Strategy profiles are ordered in row-major lexicographic order over
/// `0..strategy_labels[0].len()` x ... x `0..strategy_labels[N-1].len()`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NormalFormGame {
    /// Owning space identifier for generated cell identifiers and obstructions.
    pub space_id: Id,
    /// Ordered distinct player identifiers (length `N >= 1`).
    pub player_ids: Vec<Id>,
    /// Strategy labels per player (length `N`; each player has at least one strategy).
    pub strategy_labels: Vec<Vec<String>>,
    /// Payoff vectors indexed by lexicographic strategy profile index.
    pub payoffs: Vec<Vec<f64>>,
}

impl NormalFormGame {
    /// Creates and validates a normal-form game from a row-major payoff table.
    pub fn new(
        space_id: Id,
        player_ids: Vec<Id>,
        strategy_labels: Vec<Vec<String>>,
        payoffs: Vec<Vec<f64>>,
    ) -> Result<Self> {
        let game = Self {
            space_id,
            player_ids,
            strategy_labels,
            payoffs,
        };
        game.validate()?;
        Ok(game)
    }

    /// Creates and validates a normal-form game from `(profile, payoff)` pairs.
    ///
    /// Every strategy profile in the Cartesian product must appear exactly once.
    pub fn from_profile_payoffs(
        space_id: Id,
        player_ids: Vec<Id>,
        strategy_labels: Vec<Vec<String>>,
        entries: impl IntoIterator<Item = (Vec<usize>, Vec<f64>)>,
    ) -> Result<Self> {
        validate_dimensions(&player_ids, &strategy_labels)?;
        let dims: Vec<usize> = strategy_labels.iter().map(Vec::len).collect();
        let total = checked_profile_count(&dims, player_ids.len())?;
        let num_players = player_ids.len();
        let mut payoffs: Vec<Option<Vec<f64>>> = vec![None; total];
        for (profile, payoff) in entries {
            let idx = profile_index_for_dims(&dims, &profile)?;
            validate_payoff_vec(num_players, &payoff)?;
            if payoffs[idx].is_some() {
                return Err(bad_field(
                    "game.payoffs",
                    format!("duplicate payoff entry for profile {profile:?}"),
                ));
            }
            payoffs[idx] = Some(payoff);
        }
        let table = payoffs
            .into_iter()
            .enumerate()
            .map(|(idx, entry)| {
                entry.ok_or_else(|| {
                    bad_field(
                        "game.payoffs",
                        format!("missing payoff entry for profile index {idx}"),
                    )
                })
            })
            .collect::<Result<Vec<Vec<f64>>>>()?;
        Self::new(space_id, player_ids, strategy_labels, table)
    }

    /// Validates player dimensions, strategy labels, profile count, and finite payoffs.
    pub fn validate(&self) -> Result<()> {
        validate_dimensions(&self.player_ids, &self.strategy_labels)?;
        let dims = self.dimensions();
        let expected = checked_profile_count(&dims, self.num_players())?;
        if self.payoffs.len() != expected {
            return Err(bad_field(
                "game.payoffs",
                format!(
                    "expected {expected} payoff entries, got {}",
                    self.payoffs.len()
                ),
            ));
        }
        let num_players = self.num_players();
        for payoff in &self.payoffs {
            validate_payoff_vec(num_players, payoff)?;
        }
        Ok(())
    }

    /// Returns the number of players `N`.
    #[must_use]
    pub fn num_players(&self) -> usize {
        self.player_ids.len()
    }

    /// Returns the number of available strategies for each player.
    #[must_use]
    pub fn dimensions(&self) -> Vec<usize> {
        self.strategy_labels.iter().map(Vec::len).collect()
    }

    /// Returns the total number of strategy profiles (0 if invalid overflow).
    #[must_use]
    pub fn profile_count(&self) -> usize {
        checked_product(&self.dimensions()).unwrap_or(0)
    }

    /// Returns the lexicographic index for a strategy profile.
    pub fn profile_index(&self, profile: &[usize]) -> Result<usize> {
        profile_index_for_dims(&self.dimensions(), profile)
    }

    /// Returns the payoff vector for a strategy profile.
    pub fn payoff(&self, profile: &[usize]) -> Result<&[f64]> {
        let idx = self.profile_index(profile)?;
        self.payoffs
            .get(idx)
            .map(Vec::as_slice)
            .ok_or_else(|| bad_field("game.payoffs", "profile index out of bounds"))
    }
}

/// Oriented unilateral deviation 1-cell (`from_idx -> to_idx`) weighted by `du`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeviationEdge {
    /// Stable 1-cell identifier.
    pub edge_id: Id,
    /// Tail profile index (smaller strategy index for the deviating player).
    pub from_idx: usize,
    /// Head profile index (larger strategy index for the deviating player).
    pub to_idx: usize,
    /// Deviating player index in `0..num_players`.
    pub player_idx: usize,
    /// Deviating player identifier.
    pub player_id: Id,
    /// Payoff delta `u_player(to) - u_player(from)`.
    pub payoff_delta: f64,
}

/// Oriented 2-player deviation square 2-cell in the lifted strategy 2-complex.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeviationSquare {
    /// Stable 2-cell identifier.
    pub face_id: Id,
    /// First deviating player index (`player_a_idx < player_b_idx`).
    pub player_a_idx: usize,
    /// Second deviating player index.
    pub player_b_idx: usize,
    /// Signed boundary edges `(edge_idx, sign)` with `sign ∈ {-1, +1}`.
    pub boundary_edges: Vec<(usize, i8)>,
}

/// Finite 2-complex lifted from a [`NormalFormGame`].
///
/// Strategy profiles form 0-cells, unilateral deviations oriented from smaller to
/// larger strategy index form 1-cells weighted by payoff delta `du`, and 2-player
/// deviation squares form oriented 2-cells.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StrategyGraph {
    /// Owning space identifier.
    pub space_id: Id,
    /// Number of players in the source game.
    pub num_players: usize,
    /// Ordered 0-cell identifiers aligned with `profiles`.
    pub profile_ids: Vec<Id>,
    /// Ordered strategy profile tuples in lexicographic order.
    pub profiles: Vec<Vec<usize>>,
    /// Ordered oriented 1-cells (unilateral deviations).
    pub edges: Vec<DeviationEdge>,
    /// Ordered oriented 2-cells (2-player deviation squares).
    pub faces: Vec<DeviationSquare>,
}

impl StrategyGraph {
    /// Converts this 2-complex into input for
    /// [`higher_graphen_structure::space::hodge_decompose_1_chains`].
    #[must_use]
    pub fn to_hodge_input(&self, max_iterations: usize, tolerance: f64) -> HodgeDecompositionInput {
        let edges_1 = self
            .edges
            .iter()
            .map(|e| OrientedEdge {
                edge_id: e.edge_id.clone(),
                from_idx: e.from_idx,
                to_idx: e.to_idx,
            })
            .collect();
        let faces_2 = self
            .faces
            .iter()
            .map(|f| OrientedFace {
                face_id: f.face_id.clone(),
                boundary_edges: f.boundary_edges.clone(),
            })
            .collect();
        let edge_flow = self.edges.iter().map(|e| e.payoff_delta).collect();
        HodgeDecompositionInput {
            cell_ids_0: self.profile_ids.clone(),
            edges_1,
            faces_2,
            edge_flow,
            max_iterations,
            tolerance,
        }
    }
}

/// Lifts a validated [`NormalFormGame`] into its finite 2-complex [`StrategyGraph`].
///
/// Rejects games whose payoff table or lifted 1-cell/2-cell counts exceed
/// [`MAX_PROFILE_TABLE_BYTES`] or [`MAX_LIFTED_GRAPH_BYTES`].
pub fn build_strategy_graph(game: &NormalFormGame) -> Result<StrategyGraph> {
    game.validate()?;
    let dims = game.dimensions();
    super::validate::check_lifted_graph_budget(&dims, &game.player_ids)?;
    let strides = compute_strides(&dims);
    let profiles = enumerate_profiles(&dims);
    let profile_ids = build_profile_ids(&profiles)?;
    let (edges, edge_lookup) = build_deviation_edges(game, &profiles, &strides)?;
    let faces = build_deviation_squares(&dims, &strides, &edge_lookup)?;
    Ok(StrategyGraph {
        space_id: game.space_id.clone(),
        num_players: game.num_players(),
        profile_ids,
        profiles,
        edges,
        faces,
    })
}

pub(crate) fn bad_field(field: &str, reason: impl Into<String>) -> CoreError {
    CoreError::MalformedField {
        field: field.to_owned(),
        reason: reason.into(),
    }
}

fn validate_dimensions(player_ids: &[Id], strategy_labels: &[Vec<String>]) -> Result<()> {
    if player_ids.is_empty() {
        return Err(bad_field(
            "game.player_ids",
            "game must have at least one player",
        ));
    }
    if strategy_labels.len() != player_ids.len() {
        return Err(bad_field(
            "game.strategy_labels",
            "strategy_labels length must equal player_ids length",
        ));
    }
    let mut seen = BTreeSet::new();
    for player_id in player_ids {
        if !seen.insert(player_id) {
            return Err(bad_field(
                "game.player_ids",
                format!("duplicate player identifier {player_id}"),
            ));
        }
    }
    for (idx, labels) in strategy_labels.iter().enumerate() {
        validate_player_labels(idx, labels)?;
    }
    Ok(())
}

fn validate_player_labels(player_idx: usize, labels: &[String]) -> Result<()> {
    if labels.is_empty() {
        return Err(bad_field(
            "game.strategy_labels",
            format!("player {player_idx} must have at least one strategy"),
        ));
    }
    for label in labels {
        if label.trim().is_empty() {
            return Err(bad_field(
                "game.strategy_labels",
                format!("player {player_idx} has an empty strategy label"),
            ));
        }
    }
    Ok(())
}

fn validate_payoff_vec(num_players: usize, payoff: &[f64]) -> Result<()> {
    if payoff.len() != num_players {
        return Err(bad_field(
            "game.payoffs",
            format!(
                "payoff vector length {} must equal player count {num_players}",
                payoff.len()
            ),
        ));
    }
    for &value in payoff {
        if !value.is_finite() {
            return Err(bad_field(
                "game.payoffs",
                "payoff values must be finite numbers",
            ));
        }
    }
    Ok(())
}

pub(crate) fn checked_product(dims: &[usize]) -> Result<usize> {
    dims.iter().try_fold(1usize, |acc, &d| {
        acc.checked_mul(d)
            .ok_or_else(|| bad_field("game.dimensions", "strategy profile count overflow"))
    })
}

fn checked_profile_count(dims: &[usize], num_players: usize) -> Result<usize> {
    let total = checked_product(dims)?;
    let opt_bytes = total
        .checked_mul(std::mem::size_of::<Option<Vec<f64>>>())
        .ok_or_else(|| bad_field("game.dimensions", "payoff table allocation overflow"))?;
    let vec_bytes = total
        .checked_mul(num_players)
        .and_then(|n| n.checked_mul(std::mem::size_of::<f64>()))
        .ok_or_else(|| bad_field("game.dimensions", "payoff entry allocation overflow"))?;
    let total_bytes = opt_bytes
        .checked_add(vec_bytes)
        .ok_or_else(|| bad_field("game.dimensions", "payoff allocation size overflow"))?;
    if total_bytes > MAX_PROFILE_TABLE_BYTES {
        return Err(bad_field(
            "game.dimensions",
            format!("payoff table exceeds allocation limit of {MAX_PROFILE_TABLE_BYTES} bytes"),
        ));
    }
    Ok(total)
}

fn compute_strides(dims: &[usize]) -> Vec<usize> {
    let mut strides = vec![1usize; dims.len()];
    for i in (0..dims.len().saturating_sub(1)).rev() {
        strides[i] = strides[i + 1] * dims[i + 1];
    }
    strides
}

fn profile_index_for_dims(dims: &[usize], profile: &[usize]) -> Result<usize> {
    if profile.len() != dims.len() {
        return Err(bad_field(
            "game.profile",
            format!(
                "profile length {} must equal player count {}",
                profile.len(),
                dims.len()
            ),
        ));
    }
    let mut idx = 0usize;
    for (&s, &limit) in profile.iter().zip(dims.iter()) {
        if s >= limit {
            return Err(bad_field(
                "game.profile",
                format!("strategy index {s} out of bounds for size {limit}"),
            ));
        }
        idx = idx
            .checked_mul(limit)
            .and_then(|v| v.checked_add(s))
            .ok_or_else(|| bad_field("game.profile", "profile index calculation overflow"))?;
    }
    Ok(idx)
}

fn enumerate_profiles(dims: &[usize]) -> Vec<Vec<usize>> {
    let total = dims.iter().product::<usize>();
    let strides = compute_strides(dims);
    let mut profiles = Vec::with_capacity(total);
    for flat in 0..total {
        let mut p = Vec::with_capacity(dims.len());
        let mut rem = flat;
        for &stride in &strides {
            p.push(rem / stride);
            rem %= stride;
        }
        profiles.push(p);
    }
    profiles
}

fn format_profile_key(profile: &[usize]) -> String {
    profile
        .iter()
        .map(usize::to_string)
        .collect::<Vec<String>>()
        .join("_")
}

fn build_profile_ids(profiles: &[Vec<usize>]) -> Result<Vec<Id>> {
    profiles
        .iter()
        .map(|p| Id::new(format!("profile:{}", format_profile_key(p))))
        .collect()
}

type EdgeBuildResult = (
    Vec<DeviationEdge>,
    std::collections::BTreeMap<(usize, usize), usize>,
);

fn build_deviation_edges(
    game: &NormalFormGame,
    profiles: &[Vec<usize>],
    strides: &[usize],
) -> Result<EdgeBuildResult> {
    let dims = game.dimensions();
    let mut edges = Vec::new();
    let mut lookup = std::collections::BTreeMap::new();
    for (from_idx, profile) in profiles.iter().enumerate() {
        for (player_idx, &limit) in dims.iter().enumerate() {
            append_player_edges(
                game,
                from_idx,
                profile,
                player_idx,
                limit,
                strides[player_idx],
                &mut edges,
                &mut lookup,
            )?;
        }
    }
    Ok((edges, lookup))
}

#[allow(clippy::too_many_arguments)]
fn append_player_edges(
    game: &NormalFormGame,
    from_idx: usize,
    profile: &[usize],
    player_idx: usize,
    limit: usize,
    stride: usize,
    edges: &mut Vec<DeviationEdge>,
    lookup: &mut std::collections::BTreeMap<(usize, usize), usize>,
) -> Result<()> {
    let s_from = profile[player_idx];
    for s_to in (s_from + 1)..limit {
        let to_idx = from_idx + (s_to - s_from) * stride;
        let payoff_delta = game.payoffs[to_idx][player_idx] - game.payoffs[from_idx][player_idx];
        if !payoff_delta.is_finite() {
            return Err(bad_field(
                "game.edges.payoff_delta",
                format!(
                    "payoff delta overflows f64 on player {player_idx} deviation {from_idx}->{to_idx}"
                ),
            ));
        }
        let edge_id = Id::new(format!("dev:p{player_idx}:{from_idx}->{to_idx}"))?;
        let edge_idx = edges.len();
        lookup.insert((from_idx, to_idx), edge_idx);
        edges.push(DeviationEdge {
            edge_id,
            from_idx,
            to_idx,
            player_idx,
            player_id: game.player_ids[player_idx].clone(),
            payoff_delta,
        });
    }
    Ok(())
}

fn build_deviation_squares(
    dims: &[usize],
    strides: &[usize],
    lookup: &std::collections::BTreeMap<(usize, usize), usize>,
) -> Result<Vec<DeviationSquare>> {
    let mut faces = Vec::new();
    let num_players = dims.len();
    for i in 0..num_players {
        for j in (i + 1)..num_players {
            append_pair_squares(dims, strides, lookup, i, j, &mut faces)?;
        }
    }
    Ok(faces)
}

fn append_pair_squares(
    dims: &[usize],
    strides: &[usize],
    lookup: &std::collections::BTreeMap<(usize, usize), usize>,
    i: usize,
    j: usize,
    faces: &mut Vec<DeviationSquare>,
) -> Result<()> {
    let other_dims: Vec<usize> = dims
        .iter()
        .enumerate()
        .filter_map(|(k, &d)| (k != i && k != j).then_some(d))
        .collect();
    let other_strides: Vec<usize> = strides
        .iter()
        .enumerate()
        .filter_map(|(k, &s)| (k != i && k != j).then_some(s))
        .collect();
    for rest in enumerate_profiles(&other_dims) {
        let base: usize = rest.iter().zip(&other_strides).map(|(&r, &s)| r * s).sum();
        append_squares_for_base(
            base, dims[i], dims[j], strides[i], strides[j], i, j, lookup, faces,
        )?;
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn append_squares_for_base(
    base: usize,
    dim_i: usize,
    dim_j: usize,
    stride_i: usize,
    stride_j: usize,
    i: usize,
    j: usize,
    lookup: &std::collections::BTreeMap<(usize, usize), usize>,
    faces: &mut Vec<DeviationSquare>,
) -> Result<()> {
    for s1 in 0..dim_i {
        for s2 in (s1 + 1)..dim_i {
            for t1 in 0..dim_j {
                for t2 in (t1 + 1)..dim_j {
                    let v00 = base + s1 * stride_i + t1 * stride_j;
                    let v10 = base + s2 * stride_i + t1 * stride_j;
                    let v11 = base + s2 * stride_i + t2 * stride_j;
                    let v01 = base + s1 * stride_i + t2 * stride_j;
                    let face = make_square(i, j, v00, v10, v11, v01, lookup)?;
                    faces.push(face);
                }
            }
        }
    }
    Ok(())
}

fn make_square(
    i: usize,
    j: usize,
    v00: usize,
    v10: usize,
    v11: usize,
    v01: usize,
    lookup: &std::collections::BTreeMap<(usize, usize), usize>,
) -> Result<DeviationSquare> {
    let e0 = lookup_edge(lookup, v00, v10)?;
    let e1 = lookup_edge(lookup, v10, v11)?;
    let e2 = lookup_edge(lookup, v01, v11)?;
    let e3 = lookup_edge(lookup, v00, v01)?;
    let face_id = Id::new(format!("sq:p{i}_p{j}:{v00}_{v10}_{v11}_{v01}"))?;
    Ok(DeviationSquare {
        face_id,
        player_a_idx: i,
        player_b_idx: j,
        boundary_edges: vec![(e0, 1), (e1, 1), (e2, -1), (e3, -1)],
    })
}

fn lookup_edge(
    lookup: &std::collections::BTreeMap<(usize, usize), usize>,
    from_idx: usize,
    to_idx: usize,
) -> Result<usize> {
    lookup.get(&(from_idx, to_idx)).copied().ok_or_else(|| {
        bad_field(
            "game.faces",
            format!("missing edge ({from_idx} -> {to_idx})"),
        )
    })
}
