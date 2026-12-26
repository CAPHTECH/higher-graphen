//! Hodge decomposition, pure Nash enumeration, cycle witnesses, and obstructions.

use super::model::{bad_field, build_strategy_graph, NormalFormGame, StrategyGraph};
use super::validate::{connected_components, try_exact_potentials, validate_strategy_graph};
use crate::obstruction::{
    Counterexample, Obstruction, ObstructionExplanation, ObstructionType, RequiredResolution,
};
use higher_graphen_core::{Confidence, Id, Provenance, Result, Severity, SourceKind, SourceRef};
use higher_graphen_structure::space::{hodge_decompose_1_chains, HodgeDecompositionReport};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

const MAX_CYCLE_WITNESSES: usize = 16;

/// Configuration parameters for game-theoretic Hodge decomposition.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GameAnalysisConfig {
    /// Maximum Conjugate Gradient iterations for the exact zero-mean gradient solve
    /// and the residual `hodge_decompose_1_chains` call.
    pub max_iterations: usize,
    /// Residual tolerance for the exact zero-mean gradient solve and the residual
    /// `hodge_decompose_1_chains` call.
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
    /// Strictly positive payoff gain `du` on each step.
    pub step_gains: Vec<f64>,
    /// Total circulation (sum of step gains) around the cycle.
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
    /// Exactness score `||grad||^2 / ||flow||^2`.
    ///
    /// Mathematically equals `1.0` for exact potential games and identically zero flow;
    /// finite-precision CG reconstruction may yield a value slightly different from `1.0`
    /// within the configured solver tolerance.
    pub potential_closeness: f64,
    /// True when the normalized exact gradient solve and residual Hodge solve satisfied
    /// the scale-aware tolerance.
    pub hodge_converged: bool,
    /// Maximum normal-equation residual norm across the unit-normalized exact gradient
    /// and residual Hodge solves.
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
pub fn analyze_game_with_config(
    game: &NormalFormGame,
    config: &GameAnalysisConfig,
) -> Result<GameAnalysisReport> {
    validate_config(config)?;
    let graph = build_strategy_graph(game)?;
    analyze_strategy_graph(&graph, config)
}

/// Analyzes an already-lifted [`StrategyGraph`] using the provided configuration.
///
/// Validates all lifted 2-complex invariants, normalizes nonzero payoff flows,
/// computes the exact zero-mean graph-Laplacian projection `B_1 B_1^T phi = B_1 f`
/// via unregularized zero-mean-projected CG per connected component (avoiding ridge
/// bias on exact potential ties), passes the divergence-free residual `f - grad` into
/// `hodge_decompose_1_chains` (which uses a `1e-9`-regularized normal equation) for
/// curl/harmonic decomposition, verifies scale-aware convergence, and restores
/// physical scales with finite-range checks.
pub fn analyze_strategy_graph(
    graph: &StrategyGraph,
    config: &GameAnalysisConfig,
) -> Result<GameAnalysisReport> {
    validate_config(config)?;
    validate_strategy_graph(graph)?;
    let (hodge, total_flow_energy, potential_closeness, scaled_pots, normalized_residual, max_abs) =
        run_scaled_hodge(graph, config)?;
    let (potentials, potential_maxima, local_potential_maxima) =
        if let Some((exact, zm)) = try_exact_potentials(graph) {
            let eps = config.improvement_epsilon;
            let map = build_potential_map(graph, &zm, 1.0)?;
            (
                map,
                find_global_maxima(&exact, eps),
                find_local_maxima(graph, &exact, eps),
            )
        } else {
            let scale = if max_abs == 0.0 { 1.0 } else { max_abs };
            let eps = config.improvement_epsilon / scale;
            let map = build_potential_map(graph, &scaled_pots, scale)?;
            (
                map,
                find_global_maxima(&scaled_pots, eps),
                find_local_maxima(graph, &scaled_pots, eps),
            )
        };
    let directed_adj = build_improving_adj(graph, config.improvement_epsilon);
    let pure_nash_equilibria = enumerate_pure_nash(&directed_adj);
    let pure_nash_profile_ids = pure_nash_equilibria
        .iter()
        .map(|&idx| graph.profile_ids[idx].clone())
        .collect();
    let br_adj = build_best_response_adj(graph, config.improvement_epsilon);
    let best_response_cycles = find_best_response_cycles(graph, &br_adj);
    let obstructions = if pure_nash_equilibria.is_empty() {
        vec![build_no_nash_obstruction(
            graph,
            &hodge,
            potential_closeness,
            &best_response_cycles,
        )?]
    } else {
        Vec::new()
    };
    Ok(GameAnalysisReport {
        space_id: graph.space_id.clone(),
        hodge,
        total_flow_energy,
        potential_closeness,
        hodge_converged: true,
        normalized_residual,
        potentials,
        potential_maxima,
        local_potential_maxima,
        pure_nash_equilibria,
        pure_nash_profile_ids,
        best_response_cycles,
        obstructions,
    })
}

type ScaledHodgeOutput = (HodgeDecompositionReport, f64, f64, Vec<f64>, f64, f64);

fn run_scaled_hodge(
    graph: &StrategyGraph,
    config: &GameAnalysisConfig,
) -> Result<ScaledHodgeOutput> {
    let mut hodge_input = graph.to_hodge_input(config.max_iterations, config.tolerance);
    let max_abs = hodge_input
        .edge_flow
        .iter()
        .map(|v| v.abs())
        .fold(0.0_f64, f64::max);
    if max_abs == 0.0 {
        let hodge = hodge_decompose_1_chains(&hodge_input)?;
        let zero_pots = vec![0.0; graph.profile_ids.len()];
        return Ok((hodge, 0.0, 1.0, zero_pots, 0.0, 0.0));
    }
    let scaled_flow: Vec<f64> = hodge_input.edge_flow.iter().map(|v| v / max_abs).collect();
    let canon = canonical_edge_order(graph);
    let rhs_grad = compute_b1(graph.profile_ids.len(), graph, &canon, &scaled_flow);
    let (scaled_phi, it_g, res_g) = solve_zero_mean_laplacian(
        graph,
        &canon,
        &rhs_grad,
        config.max_iterations,
        config.tolerance,
    );
    let scaled_grad = apply_b1_t(graph, &scaled_phi);
    let residual_after_grad: Vec<f64> = scaled_flow
        .iter()
        .zip(&scaled_grad)
        .map(|(f, g)| f - g)
        .collect();
    hodge_input.edge_flow.clone_from(&residual_after_grad);
    let rem_hodge = hodge_decompose_1_chains(&hodge_input)?;
    check_hodge_convergence(
        graph,
        &rhs_grad,
        &residual_after_grad,
        res_g,
        rem_hodge.residual,
        config.tolerance,
    )?;
    let scaled_total = dot(&scaled_flow, &scaled_flow);
    let scaled_hodge = assemble_hodge_report(
        scaled_total,
        scaled_grad,
        &residual_after_grad,
        rem_hodge,
        it_g,
        res_g,
    );
    let potential_closeness = (scaled_hodge.gradient_energy / scaled_total).clamp(0.0, 1.0);
    let norm_res = scaled_hodge.residual;
    let (hodge, total_flow_energy) = rescale_hodge_report(scaled_hodge, scaled_total, max_abs)?;
    Ok((
        hodge,
        total_flow_energy,
        potential_closeness,
        scaled_phi,
        norm_res,
        max_abs,
    ))
}

fn assemble_hodge_report(
    scaled_total: f64,
    gradient_flow: Vec<f64>,
    residual_after_grad: &[f64],
    rem: HodgeDecompositionReport,
    it_g: usize,
    res_g: f64,
) -> HodgeDecompositionReport {
    let curl_flow = rem.curl_flow;
    let harmonic_flow: Vec<f64> = residual_after_grad
        .iter()
        .zip(&curl_flow)
        .map(|(r, c)| r - c)
        .collect();
    let gradient_energy = dot(&gradient_flow, &gradient_flow);
    let curl_energy = dot(&curl_flow, &curl_flow);
    let harmonic_energy = dot(&harmonic_flow, &harmonic_flow);
    HodgeDecompositionReport {
        gradient_flow,
        curl_flow,
        harmonic_flow,
        gradient_energy,
        curl_energy,
        harmonic_energy,
        gradient_ratio: gradient_energy / scaled_total,
        curl_ratio: curl_energy / scaled_total,
        harmonic_ratio: harmonic_energy / scaled_total,
        top_curl_edges: rem.top_curl_edges,
        iterations_used: it_g + rem.iterations_used,
        residual: res_g.max(rem.residual),
    }
}

fn check_hodge_convergence(
    graph: &StrategyGraph,
    rhs_grad: &[f64],
    residual_after_grad: &[f64],
    res_grad: f64,
    res_rem: f64,
    tolerance: f64,
) -> Result<()> {
    let rhs_curl = compute_b2_t(graph, residual_after_grad);
    let rhs_scale = l2_norm(rhs_grad).max(l2_norm(&rhs_curl)).max(1.0);
    let hodge_tol = tolerance * rhs_scale;
    let grad_ok = res_grad.is_finite() && res_grad <= hodge_tol;
    let rem_ok = res_rem.is_finite() && res_rem <= hodge_tol;
    if !grad_ok || !rem_ok {
        let max_res = if !grad_ok { res_grad } else { res_rem };
        return Err(bad_field(
            "game.hodge.residual",
            format!(
                "Hodge decomposition did not converge (normalized residual {max_res:.3e} > tol {hodge_tol:.3e})"
            ),
        ));
    }
    Ok(())
}

fn scaled_energy_to_physical(scaled_energy: f64, max_abs: f64) -> Result<f64> {
    if scaled_energy == 0.0 {
        return Ok(0.0);
    }
    ensure_finite((scaled_energy * max_abs) * max_abs, "game.energy")
}

fn rescale_hodge_report(
    mut rep: HodgeDecompositionReport,
    scaled_total: f64,
    max_abs: f64,
) -> Result<(HodgeDecompositionReport, f64)> {
    let total_energy = scaled_energy_to_physical(scaled_total, max_abs)?;
    rep.gradient_energy = scaled_energy_to_physical(rep.gradient_energy, max_abs)?;
    rep.curl_energy = scaled_energy_to_physical(rep.curl_energy, max_abs)?;
    rep.harmonic_energy = scaled_energy_to_physical(rep.harmonic_energy, max_abs)?;
    rep.residual = ensure_finite(rep.residual * max_abs, "game.hodge.residual")?;
    rescale_vec(&mut rep.gradient_flow, max_abs, "game.hodge.gradient_flow")?;
    rescale_vec(&mut rep.curl_flow, max_abs, "game.hodge.curl_flow")?;
    rescale_vec(&mut rep.harmonic_flow, max_abs, "game.hodge.harmonic_flow")?;
    for witness in &mut rep.top_curl_edges {
        witness.curl_value =
            ensure_finite(witness.curl_value * max_abs, "game.hodge.curl_witness")?;
    }
    Ok((rep, total_energy))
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

fn build_potential_map(
    graph: &StrategyGraph,
    pots: &[f64],
    scale: f64,
) -> Result<BTreeMap<Id, f64>> {
    graph
        .profile_ids
        .iter()
        .zip(pots.iter())
        .map(|(pid, &val)| Ok((pid.clone(), ensure_finite(val * scale, "game.potentials")?)))
        .collect()
}

fn canonical_edge_order(graph: &StrategyGraph) -> Vec<usize> {
    let mut order: Vec<usize> = (0..graph.edges.len()).collect();
    order.sort_by_key(|&ei| (graph.edges[ei].from_idx, graph.edges[ei].to_idx));
    order
}

fn compute_b1(nv: usize, graph: &StrategyGraph, canon: &[usize], flow: &[f64]) -> Vec<f64> {
    let mut div = vec![0.0; nv];
    for &ei in canon {
        let edge = &graph.edges[ei];
        div[edge.to_idx] += flow[ei];
        div[edge.from_idx] -= flow[ei];
    }
    div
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

fn apply_b1_t(graph: &StrategyGraph, phi: &[f64]) -> Vec<f64> {
    graph
        .edges
        .iter()
        .map(|e| phi[e.to_idx] - phi[e.from_idx])
        .collect()
}

fn apply_laplacian(nv: usize, graph: &StrategyGraph, canon: &[usize], phi: &[f64]) -> Vec<f64> {
    let mut y = vec![0.0; nv];
    for &ei in canon {
        let e = &graph.edges[ei];
        let g = phi[e.to_idx] - phi[e.from_idx];
        y[e.to_idx] += g;
        y[e.from_idx] -= g;
    }
    y
}

fn solve_zero_mean_laplacian(
    graph: &StrategyGraph,
    canon: &[usize],
    rhs: &[f64],
    max_iterations: usize,
    tolerance: f64,
) -> (Vec<f64>, usize, f64) {
    let nv = graph.profile_ids.len();
    let components = connected_components(nv, graph);
    let mut r = rhs.to_vec();
    project_component_zero_mean(&mut r, &components);
    let rhs_norm = l2_norm(&r).max(1.0);
    let loose_tol = tolerance * rhs_norm;
    let target_tol = loose_tol.min(1e-14 * rhs_norm);
    let mut x = vec![0.0; nv];
    let mut p = r.clone();
    let mut rs_old = dot(&r, &r);
    let mut iters = 0usize;
    for _ in 0..max_iterations {
        if rs_old.sqrt() <= target_tol {
            break;
        }
        let Some(rs_new) =
            cg_laplacian_step(graph, canon, &components, &mut x, &mut r, &mut p, rs_old)
        else {
            break;
        };
        iters += 1;
        if cg_step_converged(rs_old, rs_new, target_tol, loose_tol) {
            break;
        }
        update_search_direction(&r, &mut p, rs_new / rs_old);
        rs_old = rs_new;
    }
    project_component_zero_mean(&mut x, &components);
    let lx = apply_laplacian(nv, graph, canon, &x);
    let mut r_true: Vec<f64> = rhs.iter().zip(&lx).map(|(b, y)| b - y).collect();
    project_component_zero_mean(&mut r_true, &components);
    (x, iters, l2_norm(&r_true))
}

fn cg_laplacian_step(
    graph: &StrategyGraph,
    canon: &[usize],
    components: &[Vec<usize>],
    x: &mut [f64],
    r: &mut [f64],
    p: &mut [f64],
    rs_old: f64,
) -> Option<f64> {
    let ap = apply_laplacian(graph.profile_ids.len(), graph, canon, p);
    let denom = dot(p, &ap);
    if !denom.is_finite() || denom <= 0.0 {
        return None;
    }
    let alpha = rs_old / denom;
    for i in 0..x.len() {
        x[i] += alpha * p[i];
        r[i] -= alpha * ap[i];
    }
    project_component_zero_mean(r, components);
    Some(dot(r, r))
}

fn cg_step_converged(rs_old: f64, rs_new: f64, target_tol: f64, loose_tol: f64) -> bool {
    let res = rs_new.sqrt();
    res <= target_tol || (rs_new >= rs_old && res <= loose_tol)
}

fn update_search_direction(r: &[f64], p: &mut [f64], beta: f64) {
    for (pi, &ri) in p.iter_mut().zip(r.iter()) {
        *pi = ri + beta * *pi;
    }
}

fn project_component_zero_mean(values: &mut [f64], components: &[Vec<usize>]) {
    for members in components {
        if members.is_empty() {
            continue;
        }
        let sum: f64 = members.iter().map(|&idx| values[idx]).sum();
        let mean = sum / (members.len() as f64);
        for &idx in members {
            values[idx] -= mean;
        }
    }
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

fn find_global_maxima(potentials: &[f64], eps: f64) -> BTreeSet<usize> {
    let Some(max_val) = potentials.iter().copied().reduce(f64::max) else {
        return BTreeSet::new();
    };
    potentials
        .iter()
        .enumerate()
        .filter_map(|(idx, &val)| (val + eps >= max_val).then_some(idx))
        .collect()
}

fn find_local_maxima(graph: &StrategyGraph, potentials: &[f64], eps: f64) -> BTreeSet<usize> {
    let nv = graph.profile_ids.len();
    let mut is_local_max = vec![true; nv];
    for edge in &graph.edges {
        let diff = potentials[edge.to_idx] - potentials[edge.from_idx];
        if diff > eps {
            is_local_max[edge.from_idx] = false;
        } else if -diff > eps {
            is_local_max[edge.to_idx] = false;
        }
    }
    is_local_max
        .into_iter()
        .enumerate()
        .filter_map(|(idx, ok)| ok.then_some(idx))
        .collect()
}

#[derive(Clone, Debug)]
struct DirectedStep {
    to_idx: usize,
    player_idx: usize,
    gain: f64,
}

fn build_improving_adj(graph: &StrategyGraph, eps: f64) -> Vec<Vec<DirectedStep>> {
    let mut adj = vec![Vec::new(); graph.profile_ids.len()];
    for edge in &graph.edges {
        if edge.payoff_delta > eps {
            adj[edge.from_idx].push(DirectedStep {
                to_idx: edge.to_idx,
                player_idx: edge.player_idx,
                gain: edge.payoff_delta,
            });
        } else if -edge.payoff_delta > eps {
            adj[edge.to_idx].push(DirectedStep {
                to_idx: edge.from_idx,
                player_idx: edge.player_idx,
                gain: -edge.payoff_delta,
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

fn build_best_response_adj(graph: &StrategyGraph, eps: f64) -> Vec<Vec<DirectedStep>> {
    let improving = build_improving_adj(graph, eps);
    improving
        .into_iter()
        .map(|steps| filter_best_responses(steps, eps))
        .collect()
}

fn filter_best_responses(steps: Vec<DirectedStep>, eps: f64) -> Vec<DirectedStep> {
    let mut best_by_player: BTreeMap<usize, f64> = BTreeMap::new();
    for step in &steps {
        let entry = best_by_player.entry(step.player_idx).or_insert(step.gain);
        if step.gain > *entry {
            *entry = step.gain;
        }
    }
    steps
        .into_iter()
        .filter(|step| {
            best_by_player
                .get(&step.player_idx)
                .is_some_and(|&best| step.gain + eps >= best)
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
        "best-response cycle of length {} with total gain {:.4}",
        cycle.profile_indices.len(),
        cycle.total_gain
    ))?
    .with_assignment("cycle_length", cycle.profile_indices.len().to_string())?
    .with_assignment("total_gain", format!("{:.6}", cycle.total_gain))?
    .with_assignment("potential_closeness", format!("{potential_closeness:.6}"))?
    .with_assignment("curl_ratio", format!("{curl_ratio:.6}"))?
    .with_assignment("deviating_players", players)?;
    for pid in &cycle.profile_ids {
        ce = ce.with_path_cell(pid.clone());
    }
    Ok(ce)
}
