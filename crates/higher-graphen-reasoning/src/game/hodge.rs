//! Hodge decomposition, pure Nash enumeration, cycle witnesses, and obstructions.

use super::exact::{BigInt, BigUint};
use super::exact_kronecker::{checked_component_energy, scale_epsilon, solve_exact_projection};
use super::model::{bad_field, build_strategy_graph, NormalFormGame, StrategyGraph};
use super::validate::validate_strategy_graph;
use crate::obstruction::{
    Counterexample, Obstruction, ObstructionExplanation, ObstructionType, RequiredResolution,
};
use higher_graphen_core::{Confidence, Id, Provenance, Result, Severity, SourceKind, SourceRef};
use higher_graphen_structure::space::{hodge_decompose_1_chains, HodgeDecompositionReport};
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

const MAX_CYCLE_WITNESSES: usize = 16;

/// Configuration parameters for game-theoretic Hodge decomposition.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GameAnalysisConfig {
    /// Maximum Conjugate Gradient iterations passed to `hodge_decompose_1_chains`
    /// for the curl/harmonic residual solve (the gradient projection is solved exactly).
    pub max_iterations: usize,
    /// Residual tolerance passed to `hodge_decompose_1_chains` for the curl/harmonic
    /// residual solve (the gradient projection is solved exactly).
    pub tolerance: f64,
    /// Minimum strictly positive payoff gain required to count as an improving deviation.
    pub improvement_epsilon: f64,
}

impl Default for GameAnalysisConfig {
    fn default() -> Self {
        Self {
            max_iterations: 500,
            tolerance: 1e-10,
            improvement_epsilon: 1e-12,
        }
    }
}

/// Deterministic strictly improving `improvement_epsilon`-best-response cycle witness.
///
/// Each step is a strictly improving unilateral deviation whose gain is within
/// `improvement_epsilon` of that player's maximum available unilateral gain from
/// the current strategy profile.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BestResponseCycle {
    /// Ordered 0-cell profile identifiers around the cycle (without repeating the start).
    pub profile_ids: Vec<Id>,
    /// Ordered lexicographic profile indices aligned with `profile_ids`.
    pub profile_indices: Vec<usize>,
    /// Deviating player index for each step `k -> (k + 1) mod len`.
    pub deviating_players: Vec<usize>,
    /// Rounded `f64` payoff gain `du` on each step.
    ///
    /// Note: equilibrium and best-response decisions compare exact `BigInt` dyadic
    /// values internally, so a tiny excess (e.g. `eps + 2^-95`) may display as `eps`.
    pub step_gains: Vec<f64>,
    /// Rounded `f64` total circulation (sum of `step_gains`) around the cycle.
    pub total_gain: f64,
}

/// Complete deterministic report from game-theoretic Hodge analysis.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GameAnalysisReport {
    /// Owning space identifier.
    pub space_id: Id,
    /// Underlying discrete Hodge 1-chain decomposition report.
    pub hodge: HodgeDecompositionReport,
    /// Squared L2 energy of the original payoff-difference flow (`||flow||^2`).
    pub total_flow_energy: f64,
    /// Exact rational `||grad||^2 / ||flow||^2` rounded to `f64` (ties-to-even).
    ///
    /// Mathematically equals `1.0` for exact potential games and identically zero flow.
    pub potential_closeness: f64,
    /// True when the normalized residual Hodge solve satisfied the scale-aware tolerance.
    pub hodge_converged: bool,
    /// Normal-equation residual norm from the normalized residual `hodge_decompose_1_chains` solve.
    pub normalized_residual: f64,
    /// Reconstructed zero-mean scalar node potential per 0-cell profile identifier.
    pub potentials: BTreeMap<Id, f64>,
    /// Profile indices attaining the global maximum reconstructed potential.
    pub potential_maxima: BTreeSet<usize>,
    /// Profile indices attaining a local maximum reconstructed potential over unilateral moves.
    pub local_potential_maxima: BTreeSet<usize>,
    /// `improvement_epsilon`-pure Nash equilibrium profile indices (no unilateral deviation gain strictly exceeding `improvement_epsilon`).
    pub pure_nash_equilibria: BTreeSet<usize>,
    /// `improvement_epsilon`-pure Nash equilibrium 0-cell profile identifiers.
    pub pure_nash_profile_ids: BTreeSet<Id>,
    /// Deterministic strictly improving `improvement_epsilon`-best-response cycle witnesses.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub best_response_cycles: Vec<BestResponseCycle>,
    /// Obstructions emitted when no pure Nash equilibrium exists.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub obstructions: Vec<Obstruction>,
}

/// Runs game-theoretic Hodge analysis using [`GameAnalysisConfig::default`].
pub fn analyze_game(game: &NormalFormGame) -> Result<GameAnalysisReport> {
    analyze_game_with_config(game, &GameAnalysisConfig::default())
}

/// Runs game-theoretic Hodge decomposition, Nash enumeration, cycle detection,
/// and obstruction emission on a finite N-player [`NormalFormGame`].
///
/// Decodes exact source-payoff differences `u[to] - u[from]` (avoiding intermediate
/// `f64` subtraction rounding) for the exact rational Kronecker-sum ANOVA projection.
/// Zero-flow games short-circuit without ANOVA limits; nonzero flows require at most
/// 16 non-singleton (`n_i > 1`) players and `prod(1 + n_i) <= 65_536`.
pub fn analyze_game_with_config(
    game: &NormalFormGame,
    config: &GameAnalysisConfig,
) -> Result<GameAnalysisReport> {
    validate_config(config)?;
    let graph = build_strategy_graph(game)?;
    analyze_graph_inner(&graph, Some(game), config)
}

/// Analyzes an already-lifted [`StrategyGraph`] using the provided configuration.
///
/// Validates all lifted 2-complex invariants and projects the supplied (possibly
/// `f64`-rounded) edge deltas via the exact rational Kronecker-sum ANOVA Laplacian
/// pseudoinverse `B_1 B_1^T phi = B_1 f`. Zero-flow games short-circuit without ANOVA
/// limits; nonzero flows require at most 16 non-singleton (`n_i > 1`) players and
/// `prod(1 + n_i) <= 65_536`.
pub fn analyze_strategy_graph(
    graph: &StrategyGraph,
    config: &GameAnalysisConfig,
) -> Result<GameAnalysisReport> {
    validate_config(config)?;
    analyze_graph_inner(graph, None, config)
}

fn analyze_graph_inner(
    graph: &StrategyGraph,
    source_game: Option<&NormalFormGame>,
    config: &GameAnalysisConfig,
) -> Result<GameAnalysisReport> {
    validate_strategy_graph(graph)?;
    let stage = run_exact_hodge(graph, source_game, config)?;
    let (edge_shift, eps_scaled) = scale_epsilon(stage.e_min, config.improvement_epsilon)?;
    let directed_adj = build_improving_adj(graph, &stage.edge_nums, edge_shift, &eps_scaled);
    let pure_nash_equilibria = enumerate_pure_nash(&directed_adj);
    let pure_nash_profile_ids = pure_nash_equilibria
        .iter()
        .map(|&idx| graph.profile_ids[idx].clone())
        .collect();
    let br_adj = build_best_response_adj(directed_adj, &eps_scaled);
    let best_response_cycles = find_best_response_cycles(graph, &br_adj);
    let obstructions = if pure_nash_equilibria.is_empty() {
        vec![build_no_nash_obstruction(
            graph,
            &stage.hodge,
            stage.potential_closeness,
            &best_response_cycles,
        )?]
    } else {
        Vec::new()
    };
    Ok(GameAnalysisReport {
        space_id: graph.space_id.clone(),
        hodge: stage.hodge,
        total_flow_energy: stage.total_flow_energy,
        potential_closeness: stage.potential_closeness,
        hodge_converged: true,
        normalized_residual: stage.normalized_residual,
        potentials: stage.potentials,
        potential_maxima: stage.potential_maxima,
        local_potential_maxima: stage.local_potential_maxima,
        pure_nash_equilibria,
        pure_nash_profile_ids,
        best_response_cycles,
        obstructions,
    })
}

struct ExactHodgeOutput {
    hodge: HodgeDecompositionReport,
    total_flow_energy: f64,
    potential_closeness: f64,
    potentials: BTreeMap<Id, f64>,
    potential_maxima: BTreeSet<usize>,
    local_potential_maxima: BTreeSet<usize>,
    normalized_residual: f64,
    edge_nums: Vec<BigInt>,
    e_min: i32,
}

fn run_exact_hodge(
    graph: &StrategyGraph,
    source_game: Option<&NormalFormGame>,
    config: &GameAnalysisConfig,
) -> Result<ExactHodgeOutput> {
    let mut hodge_input = graph.to_hodge_input(config.max_iterations, config.tolerance);
    let exact = solve_exact_projection(graph, source_game, config.improvement_epsilon)?;
    if exact.max_abs_f64 == 0.0 && exact.total_energy == 0.0 {
        let hodge = hodge_decompose_1_chains(&hodge_input)?;
        return Ok(ExactHodgeOutput {
            hodge,
            total_flow_energy: 0.0,
            potential_closeness: 1.0,
            potentials: exact.potentials,
            potential_maxima: exact.global_maxima,
            local_potential_maxima: exact.local_maxima,
            normalized_residual: 0.0,
            edge_nums: exact.edge_nums,
            e_min: exact.e_min,
        });
    }
    let max_abs = exact.max_abs_f64;
    let residual_after_grad = exact.normalized_residual;
    let canon = canonical_edge_order(graph);
    hodge_input.edge_flow.clone_from(&residual_after_grad);
    let rem_hodge = hodge_decompose_1_chains(&hodge_input)?;
    let rhs_grad_norm = exact.scaled_grad_energy.sqrt();
    check_hodge_convergence(
        graph,
        rhs_grad_norm,
        &residual_after_grad,
        rem_hodge.residual,
        config.tolerance,
    )?;
    let norm_res = rem_hodge.residual;
    let hodge = assemble_hodge_report(
        &canon,
        exact.physical_grad,
        exact.gradient_energy,
        exact.potential_closeness,
        exact.scaled_total,
        max_abs,
        rem_hodge,
        &residual_after_grad,
    )?;
    Ok(ExactHodgeOutput {
        hodge,
        total_flow_energy: exact.total_energy,
        potential_closeness: exact.potential_closeness,
        potentials: exact.potentials,
        potential_maxima: exact.global_maxima,
        local_potential_maxima: exact.local_maxima,
        normalized_residual: norm_res,
        edge_nums: exact.edge_nums,
        e_min: exact.e_min,
    })
}

#[allow(clippy::too_many_arguments)]
fn assemble_hodge_report(
    canon: &[usize],
    gradient_flow: Vec<f64>,
    gradient_energy: f64,
    gradient_ratio: f64,
    scaled_total: f64,
    max_abs: f64,
    mut rem: HodgeDecompositionReport,
    residual_after_grad: &[f64],
) -> Result<HodgeDecompositionReport> {
    let curl_scaled = rem.curl_flow;
    let harm_scaled: Vec<f64> = residual_after_grad
        .iter()
        .zip(&curl_scaled)
        .map(|(r, c)| r - c)
        .collect();
    let curl_e_scaled = checked_component_energy(canon, &curl_scaled)?;
    let harm_e_scaled = checked_component_energy(canon, &harm_scaled)?;
    let denom = scaled_total.max(f64::MIN_POSITIVE);
    let mut curl_flow = curl_scaled;
    let mut harmonic_flow = harm_scaled;
    rescale_vec(&mut curl_flow, max_abs, "game.hodge.curl_flow")?;
    rescale_vec(&mut harmonic_flow, max_abs, "game.hodge.harmonic_flow")?;
    for witness in &mut rem.top_curl_edges {
        witness.curl_value =
            ensure_finite(witness.curl_value * max_abs, "game.hodge.curl_witness")?;
    }
    let curl_energy = checked_component_energy(canon, &curl_flow)?;
    let harmonic_energy = checked_component_energy(canon, &harmonic_flow)?;
    Ok(HodgeDecompositionReport {
        gradient_flow,
        curl_flow,
        harmonic_flow,
        gradient_energy,
        curl_energy,
        harmonic_energy,
        gradient_ratio,
        curl_ratio: (curl_e_scaled / denom).clamp(0.0, 1.0),
        harmonic_ratio: (harm_e_scaled / denom).clamp(0.0, 1.0),
        top_curl_edges: rem.top_curl_edges,
        iterations_used: rem.iterations_used,
        residual: ensure_finite(rem.residual * max_abs, "game.hodge.residual")?,
    })
}

fn check_hodge_convergence(
    graph: &StrategyGraph,
    rhs_grad_scaled: f64,
    residual_after_grad: &[f64],
    res_rem: f64,
    tolerance: f64,
) -> Result<()> {
    let rhs_curl = compute_b2_t(graph, residual_after_grad);
    let rhs_scale = rhs_grad_scaled.max(l2_norm(&rhs_curl)).max(1.0);
    let hodge_tol = tolerance * rhs_scale;
    if !res_rem.is_finite() || res_rem > hodge_tol {
        return Err(bad_field(
            "game.hodge.residual",
            format!(
                "Hodge decomposition did not converge (normalized residual {res_rem:.3e} > tol {hodge_tol:.3e})"
            ),
        ));
    }
    Ok(())
}

fn rescale_vec(values: &mut [f64], scale: f64, field: &str) -> Result<()> {
    for v in values {
        *v = ensure_finite(*v * scale, field)?;
    }
    Ok(())
}

fn ensure_finite(val: f64, field: &str) -> Result<f64> {
    if val.is_finite() {
        Ok(val)
    } else {
        Err(bad_field(field, "computed value overflows f64"))
    }
}

fn canonical_edge_order(graph: &StrategyGraph) -> Vec<usize> {
    let mut order: Vec<usize> = (0..graph.edges.len()).collect();
    order.sort_by_key(|&ei| (graph.edges[ei].from_idx, graph.edges[ei].to_idx));
    order
}

fn compute_b2_t(graph: &StrategyGraph, flow: &[f64]) -> Vec<f64> {
    graph
        .faces
        .iter()
        .map(|face| {
            face.boundary_edges
                .iter()
                .map(|&(ei, sign)| (sign as f64) * flow[ei])
                .sum()
        })
        .collect()
}

fn dot(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b.iter()).map(|(x, y)| x * y).sum()
}

fn l2_norm(values: &[f64]) -> f64 {
    dot(values, values).sqrt()
}

fn validate_config(config: &GameAnalysisConfig) -> Result<()> {
    if config.max_iterations == 0 {
        return Err(bad_field(
            "game.config.max_iterations",
            "max_iterations must be greater than zero",
        ));
    }
    if !config.tolerance.is_finite() || config.tolerance <= 0.0 {
        return Err(bad_field(
            "game.config.tolerance",
            "tolerance must be finite and strictly positive",
        ));
    }
    if !config.improvement_epsilon.is_finite() || config.improvement_epsilon < 0.0 {
        return Err(bad_field(
            "game.config.improvement_epsilon",
            "improvement_epsilon must be finite and non-negative",
        ));
    }
    Ok(())
}

#[derive(Clone, Debug)]
struct DirectedStep {
    to_idx: usize,
    player_idx: usize,
    gain_scaled: BigUint,
    gain: f64,
}

fn build_improving_adj(
    graph: &StrategyGraph,
    edge_nums: &[BigInt],
    edge_shift: usize,
    eps_scaled: &BigUint,
) -> Vec<Vec<DirectedStep>> {
    let mut adj = vec![Vec::new(); graph.profile_ids.len()];
    for (edge, num) in graph.edges.iter().zip(edge_nums) {
        if num.is_zero() {
            continue;
        }
        let gain_scaled = num.mag.shl(edge_shift);
        if gain_scaled.cmp_mag(eps_scaled) == Ordering::Greater {
            let (src, dst) = if num.neg {
                (edge.to_idx, edge.from_idx)
            } else {
                (edge.from_idx, edge.to_idx)
            };
            adj[src].push(DirectedStep {
                to_idx: dst,
                player_idx: edge.player_idx,
                gain_scaled,
                gain: edge.payoff_delta.abs(),
            });
        }
    }
    for list in &mut adj {
        list.sort_by_key(|step| (step.to_idx, step.player_idx));
    }
    adj
}

fn enumerate_pure_nash(improving_adj: &[Vec<DirectedStep>]) -> BTreeSet<usize> {
    improving_adj
        .iter()
        .enumerate()
        .filter_map(|(idx, outgoing)| outgoing.is_empty().then_some(idx))
        .collect()
}

fn build_best_response_adj(
    improving: Vec<Vec<DirectedStep>>,
    eps_scaled: &BigUint,
) -> Vec<Vec<DirectedStep>> {
    improving
        .into_iter()
        .map(|steps| filter_best_responses(steps, eps_scaled))
        .collect()
}

fn filter_best_responses(steps: Vec<DirectedStep>, eps_scaled: &BigUint) -> Vec<DirectedStep> {
    let mut best_by_player: BTreeMap<usize, BigUint> = BTreeMap::new();
    for step in &steps {
        let entry = best_by_player
            .entry(step.player_idx)
            .or_insert_with(|| step.gain_scaled.clone());
        if step.gain_scaled.cmp_mag(entry) == Ordering::Greater {
            *entry = step.gain_scaled.clone();
        }
    }
    steps
        .into_iter()
        .filter(|step| {
            best_by_player.get(&step.player_idx).is_some_and(|best| {
                step.gain_scaled.add_mag(eps_scaled).cmp_mag(best) != Ordering::Less
            })
        })
        .collect()
}

struct CycleSearch<'a> {
    graph: &'a StrategyGraph,
    adj: &'a [Vec<DirectedStep>],
    color: Vec<u8>,
    stack_nodes: Vec<usize>,
    stack_steps: Vec<DirectedStep>,
    seen: BTreeSet<Vec<usize>>,
    cycles: Vec<BestResponseCycle>,
}

fn find_best_response_cycles(
    graph: &StrategyGraph,
    adj: &[Vec<DirectedStep>],
) -> Vec<BestResponseCycle> {
    let mut search = CycleSearch {
        graph,
        adj,
        color: vec![0u8; graph.profile_ids.len()],
        stack_nodes: Vec::new(),
        stack_steps: Vec::new(),
        seen: BTreeSet::new(),
        cycles: Vec::new(),
    };
    for start in 0..graph.profile_ids.len() {
        if search.cycles.len() >= MAX_CYCLE_WITNESSES {
            break;
        }
        if search.color[start] == 0 {
            dfs_cycles(start, &mut search);
        }
    }
    search.cycles
}

fn dfs_cycles(u: usize, search: &mut CycleSearch<'_>) {
    search.color[u] = 1;
    search.stack_nodes.push(u);
    for step in &search.adj[u] {
        if search.cycles.len() >= MAX_CYCLE_WITNESSES {
            break;
        }
        handle_dfs_step(step, search);
    }
    search.stack_nodes.pop();
    search.color[u] = 2;
}

fn handle_dfs_step(step: &DirectedStep, search: &mut CycleSearch<'_>) {
    let v = step.to_idx;
    if search.color[v] == 1 {
        record_cycle(v, step, search);
    } else if search.color[v] == 0 {
        search.stack_steps.push(step.clone());
        dfs_cycles(v, search);
        search.stack_steps.pop();
    }
}

fn record_cycle(target: usize, closing: &DirectedStep, search: &mut CycleSearch<'_>) {
    let Some(pos) = search.stack_nodes.iter().position(|&n| n == target) else {
        return;
    };
    let raw_nodes = &search.stack_nodes[pos..];
    let mut raw_steps: Vec<&DirectedStep> = search.stack_steps[pos..].iter().collect();
    raw_steps.push(closing);
    let min_offset = min_index_offset(raw_nodes);
    let len = raw_nodes.len();
    let profile_indices: Vec<usize> = (0..len)
        .map(|k| raw_nodes[(min_offset + k) % len])
        .collect();
    if !search.seen.insert(profile_indices.clone()) {
        return;
    }
    let ordered_steps: Vec<&DirectedStep> = (0..len)
        .map(|k| raw_steps[(min_offset + k) % len])
        .collect();
    let profile_ids = profile_indices
        .iter()
        .map(|&idx| search.graph.profile_ids[idx].clone())
        .collect();
    let deviating_players = ordered_steps.iter().map(|s| s.player_idx).collect();
    let step_gains: Vec<f64> = ordered_steps.iter().map(|s| s.gain).collect();
    let total_gain = step_gains.iter().sum();
    search.cycles.push(BestResponseCycle {
        profile_ids,
        profile_indices,
        deviating_players,
        step_gains,
        total_gain,
    });
}

fn min_index_offset(nodes: &[usize]) -> usize {
    nodes
        .iter()
        .enumerate()
        .min_by_key(|&(_, &val)| val)
        .map_or(0, |(idx, _)| idx)
}

fn build_no_nash_obstruction(
    graph: &StrategyGraph,
    hodge: &HodgeDecompositionReport,
    potential_closeness: f64,
    cycles: &[BestResponseCycle],
) -> Result<Obstruction> {
    let obs_id = Id::new(format!("obs:game_no_pure_nash:{}", graph.space_id))?;
    let prov = Provenance::new(
        SourceRef::new(SourceKind::custom("game_hodge")?).with_uri("higher-graphen://game")?,
        Confidence::new(1.0)?,
    );
    let summary = format!(
        "no pure Nash equilibrium across {} strategy profiles \
         (potential_closeness={potential_closeness:.4}, curl_ratio={:.4}, harmonic_ratio={:.4})",
        graph.profile_ids.len(),
        hodge.curl_ratio,
        hodge.harmonic_ratio
    );
    let mut obs = Obstruction::new(
        obs_id,
        graph.space_id.clone(),
        ObstructionType::custom("no_pure_nash_equilibrium")?,
        ObstructionExplanation::new(summary)?.with_details(format!(
            "found {} deterministic improvement_epsilon-best-response cycle witness(es)",
            cycles.len()
        ))?,
        Severity::High,
        prov,
    )
    .with_required_resolution(RequiredResolution::new(
        "admit mixed strategies, shape payoffs to suppress curl, or add tie-breaking constraints",
    )?);
    if let Some(cycle) = cycles.first() {
        for pid in &cycle.profile_ids {
            obs = obs.with_location_cell(pid.clone());
        }
        obs = obs.with_counterexample(build_cycle_counterexample(
            cycle,
            potential_closeness,
            hodge.curl_ratio,
        )?);
    }
    Ok(obs)
}

fn build_cycle_counterexample(
    cycle: &BestResponseCycle,
    potential_closeness: f64,
    curl_ratio: f64,
) -> Result<Counterexample> {
    let players = cycle
        .deviating_players
        .iter()
        .map(usize::to_string)
        .collect::<Vec<String>>()
        .join(",");
    let mut ce = Counterexample::new(format!(
        "best-response cycle of length {} with total gain {:e}",
        cycle.profile_indices.len(),
        cycle.total_gain
    ))?
    .with_assignment("cycle_length", cycle.profile_indices.len().to_string())?
    .with_assignment("total_gain", format!("{:e}", cycle.total_gain))?
    .with_assignment("potential_closeness", format!("{potential_closeness:.6}"))?
    .with_assignment("curl_ratio", format!("{curl_ratio:.6}"))?
    .with_assignment("deviating_players", players)?;
    for pid in &cycle.profile_ids {
        ce = ce.with_path_cell(pid.clone());
    }
    Ok(ce)
}

#[cfg(test)]
mod tests {
    use super::super::model::DeviationEdge;
    use super::*;

    fn id(value: &str) -> Id {
        Id::new(value).expect("valid id")
    }

    fn mk_1p4(ds: &[f64]) -> StrategyGraph {
        let pairs = [(0, 1), (0, 2), (0, 3), (1, 2), (1, 3), (2, 3)];
        let edges = pairs
            .iter()
            .zip(ds)
            .map(|(&(f, t), &d)| DeviationEdge {
                edge_id: id(&format!("e:{f}->{t}")),
                from_idx: f,
                to_idx: t,
                player_idx: 0,
                player_id: id("p0"),
                payoff_delta: d,
            })
            .collect();
        let profile_ids = (0..4).map(|i| id(&format!("p:{i}"))).collect();
        let profiles = (0..4).map(|i| vec![i]).collect();
        StrategyGraph {
            space_id: id("space:int"),
            num_players: 1,
            profile_ids,
            profiles,
            edges,
            faces: vec![],
        }
    }

    fn perms_4() -> Vec<[usize; 4]> {
        let mut out = Vec::with_capacity(24);
        for a in 0..4 {
            for b in (0..4).filter(|&b| b != a) {
                for c in (0..4).filter(|&c| c != a && c != b) {
                    out.push([a, b, c, 6 - a - b - c]);
                }
            }
        }
        out
    }

    #[test]
    fn integrability_rejects_cycles_self_loops_and_cardinal_errors() {
        let cfg = GameAnalysisConfig::default();
        let pairs = [(0, 1), (0, 2), (0, 3), (1, 2), (1, 3), (2, 3)];
        let check_perms = |base: [f64; 6], needle: &str| {
            for perm in perms_4() {
                let mut ds = [0.0; 6];
                for (idx, &(a, b)) in pairs.iter().enumerate() {
                    let (ra, rb, d) = (perm[a], perm[b], base[idx]);
                    let (f, t, v) = if ra < rb { (ra, rb, d) } else { (rb, ra, -d) };
                    ds[pairs.iter().position(|&p| p == (f, t)).unwrap()] = v;
                }
                let e = format!(
                    "{}",
                    analyze_strategy_graph(&mk_1p4(&ds), &cfg).unwrap_err()
                );
                assert!(e.contains(needle), "{needle}: {e}");
            }
        };
        let cyc = "non-integrable unilateral preference cycle";
        for mag in [1e10, 1e14, 1e15] {
            check_perms([mag, mag, mag, 1.0, -1.0, 1.0], cyc);
        }
        check_perms(
            [1e15, 1e15, 1e15, 1.0, 1.0, 1.0],
            "non-integrable unilateral payoff deltas",
        );
        let se = format!(
            "{}",
            analyze_strategy_graph(&mk_1p4(&[0.0, 1.0, 2.0, 0.0, 2.0, 2.0]), &cfg).unwrap_err()
        );
        let pe = format!(
            "{}",
            analyze_strategy_graph(&mk_1p4(&[0.0, 1.0, 2.0, 1.5, 2.0, 1.0]), &cfg).unwrap_err()
        );
        assert!(se.contains(cyc) && pe.contains("non-integrable unilateral payoff deltas"));
    }
}
