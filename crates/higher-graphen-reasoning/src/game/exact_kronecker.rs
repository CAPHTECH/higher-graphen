//! Exact Kronecker-sum ANOVA Laplacian pseudoinverse over product strategy spaces.

use super::exact::{decode_f64_exact, exact_sum_squares, rational_to_f64_checked, BigInt, BigUint};
use super::model::{bad_field, NormalFormGame, StrategyGraph};
use higher_graphen_core::{Id, Result};
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

/// Maximum number of non-singleton (`n_i > 1`) players supported by exact ANOVA projection.
pub(crate) const MAX_ANOVA_ACTIVE_PLAYERS: usize = 16;
/// Maximum size `prod_i (1 + n_i)` over non-singleton players for exact ANOVA projection.
pub(crate) const MAX_ANOVA_ENTRIES: usize = 65_536;

/// Complete exact rational solution for `B_1 B_1^T phi = B_1 f`, residual, and maxima.
pub(crate) struct ExactProjection {
    pub(crate) total_energy: f64,
    pub(crate) gradient_energy: f64,
    pub(crate) scaled_grad_energy: f64,
    pub(crate) potential_closeness: f64,
    pub(crate) max_abs_f64: f64,
    pub(crate) scaled_total: f64,
    pub(crate) edge_nums: Vec<BigInt>,
    pub(crate) e_min: i32,
    pub(crate) potentials: BTreeMap<Id, f64>,
    pub(crate) global_maxima: BTreeSet<usize>,
    pub(crate) local_maxima: BTreeSet<usize>,
    pub(crate) physical_grad: Vec<f64>,
    pub(crate) normalized_residual: Vec<f64>,
}

/// Computes the exact Moore-Penrose gradient projection via the Kronecker-sum ANOVA
/// decomposition of `L = sum_i n_i P_i` over active (non-singleton) axes.
///
/// When `source_game` is provided, edge deltas are decoded from exact source payoffs
/// `u[to] - u[from]` without intermediate `f64` subtraction rounding.
pub(crate) fn solve_exact_projection(
    graph: &StrategyGraph,
    source_game: Option<&NormalFormGame>,
    improvement_epsilon: f64,
) -> Result<ExactProjection> {
    let dims = infer_dims(graph)?;
    let strides = compute_strides(&dims);
    let nv = graph.profiles.len();
    let (edge_nums, e_min) = decode_edges(graph, source_game)?;
    let max_edge_mag = edge_nums
        .iter()
        .map(|m| &m.mag)
        .max_by(|a, b| a.cmp_mag(b))
        .cloned()
        .unwrap_or_else(BigUint::zero);
    if max_edge_mag.is_zero() {
        return zero_flow_projection(graph, nv);
    }
    let (active_dims, active_strides) = filter_active_axes(&dims, &strides);
    check_anova_budget(&active_dims)?;
    let rhs = compute_b1_exact(nv, graph, &edge_nums);
    let lcm = compute_eigenvalue_lcm(&active_dims)?;
    let mut phi_num = vec![BigInt::zero(); nv];
    anova_accumulate(
        &active_dims,
        &active_strides,
        &rhs,
        &lcm,
        0,
        0,
        0,
        &mut phi_num,
    );
    let denom = compute_total_denom(&active_dims, &lcm)?;
    finish_exact_projection(
        graph,
        edge_nums,
        &phi_num,
        &denom,
        &max_edge_mag,
        e_min,
        improvement_epsilon,
    )
}

fn zero_flow_projection(graph: &StrategyGraph, nv: usize) -> Result<ExactProjection> {
    let potentials = graph
        .profile_ids
        .iter()
        .map(|id| (id.clone(), 0.0))
        .collect();
    let all: BTreeSet<usize> = (0..nv).collect();
    Ok(ExactProjection {
        total_energy: 0.0,
        gradient_energy: 0.0,
        scaled_grad_energy: 0.0,
        potential_closeness: 1.0,
        max_abs_f64: 0.0,
        scaled_total: 0.0,
        edge_nums: vec![BigInt::zero(); graph.edges.len()],
        e_min: 0,
        potentials,
        global_maxima: all.clone(),
        local_maxima: all,
        physical_grad: vec![0.0; graph.edges.len()],
        normalized_residual: vec![0.0; graph.edges.len()],
    })
}

fn pos_rat_f64(mag: &BigUint, den: &BigUint, exp2: i32, field: &str) -> Result<f64> {
    rational_to_f64_checked(
        &BigInt {
            neg: false,
            mag: mag.clone(),
        },
        den,
        exp2,
        field,
    )
}

fn finish_exact_projection(
    graph: &StrategyGraph,
    edge_nums: Vec<BigInt>,
    phi_num: &[BigInt],
    denom: &BigUint,
    max_edge_mag: &BigUint,
    e_min: i32,
    improvement_epsilon: f64,
) -> Result<ExactProjection> {
    let one = BigUint::one();
    let (total_num, total_exp) = exact_total_energy(&edge_nums, e_min);
    let total_energy = pos_rat_f64(&total_num, &one, total_exp, "game.energy")?;
    let max_abs_f64 = pos_rat_f64(max_edge_mag, &one, e_min, "game.energy")?;
    let max_sq = max_edge_mag.mul_mag(max_edge_mag);
    let scaled_total = pos_rat_f64(&total_num, &max_sq, 0, "game.energy")?;
    let (grad_nums, grad_energy_num) = compute_exact_gradients(graph, phi_num);
    let grad_denom_sq = denom.mul_mag(denom);
    let gradient_energy = pos_rat_f64(&grad_energy_num, &grad_denom_sq, 2 * e_min, "game.energy")?;
    let scaled_grad_energy = pos_rat_f64(
        &grad_energy_num,
        &grad_denom_sq.mul_mag(&max_sq),
        0,
        "game.energy",
    )?;
    let potential_closeness = pos_rat_f64(
        &grad_energy_num,
        &total_num.mul_mag(&grad_denom_sq),
        0,
        "game.potential_closeness",
    )?
    .clamp(0.0, 1.0);
    let (physical_grad, normalized_residual) =
        build_grad_and_residual(&edge_nums, &grad_nums, denom, max_edge_mag, e_min)?;
    let potentials = build_potentials(graph, phi_num, denom, e_min)?;
    let (global_maxima, local_maxima) =
        classify_maxima_exact(graph, phi_num, denom, e_min, improvement_epsilon)?;
    Ok(ExactProjection {
        total_energy,
        gradient_energy,
        scaled_grad_energy,
        potential_closeness,
        max_abs_f64,
        scaled_total,
        edge_nums,
        e_min,
        potentials,
        global_maxima,
        local_maxima,
        physical_grad,
        normalized_residual,
    })
}

fn filter_active_axes(dims: &[usize], strides: &[usize]) -> (Vec<usize>, Vec<usize>) {
    dims.iter()
        .zip(strides)
        .filter(|(&d, _)| d > 1)
        .map(|(&d, &s)| (d, s))
        .unzip()
}

fn infer_dims(graph: &StrategyGraph) -> Result<Vec<usize>> {
    let mut dims = vec![0usize; graph.num_players];
    for profile in &graph.profiles {
        for (p, &s) in profile.iter().enumerate() {
            if s + 1 > dims[p] {
                dims[p] = s + 1;
            }
        }
    }
    if dims.contains(&0) {
        return Err(bad_field("game.dimensions", "empty strategy dimension"));
    }
    Ok(dims)
}

fn check_anova_budget(dims: &[usize]) -> Result<()> {
    if dims.len() > MAX_ANOVA_ACTIVE_PLAYERS {
        return Err(bad_field(
            "game.dimensions",
            "exact Kronecker projection supports at most 16 non-singleton players",
        ));
    }
    let total = dims.iter().try_fold(1usize, |acc, &d| {
        d.checked_add(1).and_then(|v| acc.checked_mul(v))
    });
    match total {
        Some(n) if n <= MAX_ANOVA_ENTRIES => Ok(()),
        _ => Err(bad_field(
            "game.dimensions",
            "exact Kronecker ANOVA table exceeds budget",
        )),
    }
}

fn compute_strides(dims: &[usize]) -> Vec<usize> {
    let mut strides = vec![1usize; dims.len()];
    for i in (0..dims.len().saturating_sub(1)).rev() {
        strides[i] = strides[i + 1] * dims[i + 1];
    }
    strides
}

fn decode_edges(
    graph: &StrategyGraph,
    source_game: Option<&NormalFormGame>,
) -> Result<(Vec<BigInt>, i32)> {
    if let Some(game) = source_game {
        return decode_source_payoff_deltas(graph, game);
    }
    let mut raw = Vec::with_capacity(graph.edges.len());
    let mut min_exp = i32::MAX;
    for edge in &graph.edges {
        let (m, e) = decode_f64_exact(edge.payoff_delta)
            .ok_or_else(|| bad_field("game.edges", "non-finite payoff_delta"))?;
        if !m.is_zero() {
            min_exp = min_exp.min(e);
        }
        raw.push((m, e));
    }
    let e_min = if min_exp == i32::MAX { 0 } else { min_exp };
    let nums = raw
        .into_iter()
        .map(|(m, e)| {
            if m.is_zero() {
                m
            } else {
                m.shl((e - e_min) as usize)
            }
        })
        .collect();
    Ok((nums, e_min))
}

fn decode_source_payoff_deltas(
    graph: &StrategyGraph,
    game: &NormalFormGame,
) -> Result<(Vec<BigInt>, i32)> {
    let mut pairs = Vec::with_capacity(graph.edges.len());
    let mut min_exp = i32::MAX;
    for edge in &graph.edges {
        let (mt, et) = decode_f64_exact(game.payoffs[edge.to_idx][edge.player_idx])
            .ok_or_else(|| bad_field("game.payoffs", "non-finite payoff"))?;
        let (mf, ef) = decode_f64_exact(game.payoffs[edge.from_idx][edge.player_idx])
            .ok_or_else(|| bad_field("game.payoffs", "non-finite payoff"))?;
        if !mt.is_zero() {
            min_exp = min_exp.min(et);
        }
        if !mf.is_zero() {
            min_exp = min_exp.min(ef);
        }
        pairs.push((mt, et, mf, ef));
    }
    let e_min = if min_exp == i32::MAX { 0 } else { min_exp };
    let nums = pairs
        .into_iter()
        .map(|(mt, et, mf, ef)| {
            let t = if mt.is_zero() {
                mt
            } else {
                mt.shl((et - e_min) as usize)
            };
            let f = if mf.is_zero() {
                mf
            } else {
                mf.shl((ef - e_min) as usize)
            };
            t.sub(&f)
        })
        .collect();
    Ok((nums, e_min))
}

fn compute_b1_exact(nv: usize, graph: &StrategyGraph, edge_nums: &[BigInt]) -> Vec<BigInt> {
    let mut div = vec![BigInt::zero(); nv];
    for (edge, num) in graph.edges.iter().zip(edge_nums) {
        div[edge.to_idx] = div[edge.to_idx].add(num);
        div[edge.from_idx] = div[edge.from_idx].sub(num);
    }
    div
}

fn compute_eigenvalue_lcm(dims: &[usize]) -> Result<BigUint> {
    let k = dims.len();
    let mut lcm = BigUint::one();
    for mask in 1usize..(1usize << k) {
        let mut lam = 0u64;
        for (i, &d) in dims.iter().enumerate() {
            if (mask & (1usize << i)) != 0 {
                lam = lam
                    .checked_add(d as u64)
                    .ok_or_else(|| bad_field("game.dimensions", "eigenvalue overflow"))?;
            }
        }
        lcm = lcm_big_u64(&lcm, lam);
    }
    Ok(lcm)
}

fn lcm_big_u64(a: &BigUint, b: u64) -> BigUint {
    let b_big = BigUint::from_u64(b);
    let (_, rem) = a.div_rem(&b_big);
    let g = super::exact::gcd_u64(rem.to_u64_low(), b);
    let mult = b / g.max(1);
    a.mul_u64(mult)
}

fn compute_total_denom(dims: &[usize], lcm: &BigUint) -> Result<BigUint> {
    let n = dims.iter().try_fold(1u64, |acc, &d| {
        acc.checked_mul(d as u64)
            .ok_or_else(|| bad_field("game.dimensions", "profile count overflow"))
    })?;
    Ok(lcm.mul_u64(n))
}

#[allow(clippy::too_many_arguments)]
fn anova_accumulate(
    dims: &[usize],
    strides: &[usize],
    g: &[BigInt],
    lcm: &BigUint,
    axis: usize,
    mask: usize,
    lambda: u64,
    phi_num: &mut [BigInt],
) {
    if g.iter().all(BigInt::is_zero) {
        return;
    }
    if axis == dims.len() {
        if mask != 0 {
            let (coeff, _) = lcm.div_rem(&BigUint::from_u64(lambda));
            for (dst, src) in phi_num.iter_mut().zip(g) {
                let term = BigInt {
                    neg: src.neg && !src.is_zero(),
                    mag: src.mag.mul_mag(&coeff),
                };
                *dst = dst.add(&term);
            }
        }
        return;
    }
    let (avg, dev) = split_axis(g, dims[axis], strides[axis]);
    anova_accumulate(dims, strides, &avg, lcm, axis + 1, mask, lambda, phi_num);
    anova_accumulate(
        dims,
        strides,
        &dev,
        lcm,
        axis + 1,
        mask | (1usize << axis),
        lambda + dims[axis] as u64,
        phi_num,
    );
}

fn split_axis(g: &[BigInt], dim: usize, stride: usize) -> (Vec<BigInt>, Vec<BigInt>) {
    let nv = g.len();
    let block = dim * stride;
    let mut avg = vec![BigInt::zero(); nv];
    let mut dev = vec![BigInt::zero(); nv];
    for start in (0..nv).step_by(block) {
        for off in 0..stride {
            let mut sum = BigInt::zero();
            for s in 0..dim {
                sum = sum.add(&g[start + s * stride + off]);
            }
            for s in 0..dim {
                let idx = start + s * stride + off;
                dev[idx] = g[idx].mul_u64(dim as u64).sub(&sum);
                avg[idx] = sum.clone();
            }
        }
    }
    (avg, dev)
}

fn exact_total_energy(edge_nums: &[BigInt], e_min: i32) -> (BigUint, i32) {
    let mut sum = BigUint::zero();
    for m in edge_nums {
        sum = sum.add_mag(&m.mag.mul_mag(&m.mag));
    }
    (sum, 2 * e_min)
}

fn compute_exact_gradients(graph: &StrategyGraph, phi_num: &[BigInt]) -> (Vec<BigInt>, BigUint) {
    let mut grads = Vec::with_capacity(graph.edges.len());
    let mut sum_sq = BigUint::zero();
    for edge in &graph.edges {
        let g = phi_num[edge.to_idx].sub(&phi_num[edge.from_idx]);
        sum_sq = sum_sq.add_mag(&g.mag.mul_mag(&g.mag));
        grads.push(g);
    }
    (grads, sum_sq)
}

fn build_grad_and_residual(
    edge_nums: &[BigInt],
    grad_nums: &[BigInt],
    denom: &BigUint,
    max_edge_mag: &BigUint,
    e_min: i32,
) -> Result<(Vec<f64>, Vec<f64>)> {
    let res_denom = denom.mul_mag(max_edge_mag);
    let mut phys = Vec::with_capacity(grad_nums.len());
    let mut norm_res = Vec::with_capacity(grad_nums.len());
    for (f, g) in edge_nums.iter().zip(grad_nums) {
        phys.push(rational_to_f64_checked(
            g,
            denom,
            e_min,
            "game.hodge.gradient_flow",
        )?);
        let d_f = BigInt {
            neg: f.neg && !f.is_zero(),
            mag: f.mag.mul_mag(denom),
        };
        let r_num = d_f.sub(g);
        norm_res.push(rational_to_f64_checked(
            &r_num,
            &res_denom,
            0,
            "game.hodge.residual",
        )?);
    }
    Ok((phys, norm_res))
}

fn build_potentials(
    graph: &StrategyGraph,
    phi_num: &[BigInt],
    denom: &BigUint,
    e_min: i32,
) -> Result<BTreeMap<Id, f64>> {
    graph
        .profile_ids
        .iter()
        .zip(phi_num)
        .map(|(pid, n)| {
            Ok((
                pid.clone(),
                rational_to_f64_checked(n, denom, e_min, "game.potentials")?,
            ))
        })
        .collect()
}

/// Aligns a finite non-negative `eps` with integer numerators scaled at `2^e_min`.
/// Returns `(edge_shift, eps_scaled)` so `edge_mag << edge_shift` compares directly to `eps_scaled`.
pub(crate) fn scale_epsilon(e_min: i32, eps: f64) -> Result<(usize, BigUint)> {
    let (m_eps, e_eps) =
        decode_f64_exact(eps).ok_or_else(|| bad_field("game.config.improvement_epsilon", "NaN"))?;
    if m_eps.is_zero() {
        return Ok((0, BigUint::zero()));
    }
    let e_common = e_min.min(e_eps);
    Ok((
        (e_min - e_common) as usize,
        m_eps.shl((e_eps - e_common) as usize).mag,
    ))
}

fn classify_maxima_exact(
    graph: &StrategyGraph,
    phi_num: &[BigInt],
    denom: &BigUint,
    e_min: i32,
    eps: f64,
) -> Result<(BTreeSet<usize>, BTreeSet<usize>)> {
    let (lhs_shift, eps_mag) = scale_epsilon(e_min, eps)?;
    let eps_scaled = BigInt {
        neg: false,
        mag: eps_mag.mul_mag(denom),
    };
    let global = global_maxima_big(phi_num, lhs_shift, &eps_scaled);
    let local = local_maxima_big(graph, phi_num, lhs_shift, &eps_scaled);
    Ok((global, local))
}

fn global_maxima_big(phi_num: &[BigInt], shift: usize, eps_scaled: &BigInt) -> BTreeSet<usize> {
    let Some(max_val) = phi_num.iter().max_by(|a, b| a.cmp_val(b)) else {
        return BTreeSet::new();
    };
    phi_num
        .iter()
        .enumerate()
        .filter_map(|(idx, v)| {
            let gap = max_val.sub(v).shl(shift);
            (gap.cmp_val(eps_scaled) != Ordering::Greater).then_some(idx)
        })
        .collect()
}

fn local_maxima_big(
    graph: &StrategyGraph,
    phi_num: &[BigInt],
    shift: usize,
    eps_scaled: &BigInt,
) -> BTreeSet<usize> {
    let mut is_local = vec![true; graph.profile_ids.len()];
    for edge in &graph.edges {
        let diff = phi_num[edge.to_idx].sub(&phi_num[edge.from_idx]).shl(shift);
        let neg_diff = BigInt {
            neg: !diff.neg && !diff.is_zero(),
            mag: diff.mag.clone(),
        };
        if diff.cmp_val(eps_scaled) == Ordering::Greater {
            is_local[edge.from_idx] = false;
        } else if neg_diff.cmp_val(eps_scaled) == Ordering::Greater {
            is_local[edge.to_idx] = false;
        }
    }
    is_local
        .into_iter()
        .enumerate()
        .filter_map(|(idx, ok)| ok.then_some(idx))
        .collect()
}

/// Computes canonical-order exact `sum_i v_i^2` checking strictly against `f64::MAX`.
pub(crate) fn checked_component_energy(canon: &[usize], values: &[f64]) -> Result<f64> {
    let ordered: Vec<f64> = canon.iter().map(|&ei| values[ei]).collect();
    let (sum, exp2) = exact_sum_squares(&ordered)?;
    rational_to_f64_checked(
        &BigInt {
            neg: false,
            mag: sum,
        },
        &BigUint::one(),
        exp2,
        "game.energy",
    )
}

#[cfg(test)]
mod tests {
    use super::super::hodge::{analyze_strategy_graph, GameAnalysisConfig};
    use super::super::model::{build_strategy_graph, NormalFormGame, StrategyGraph};
    use higher_graphen_core::{CoreError, Id};
    use std::collections::BTreeSet;

    fn id(s: &str) -> Id {
        Id::new(s).expect("id")
    }

    fn game_2p(la: &[&str], lb: &[&str], payoffs: Vec<Vec<f64>>) -> NormalFormGame {
        let la = la.iter().map(|s| (*s).to_owned()).collect();
        let lb = lb.iter().map(|s| (*s).to_owned()).collect();
        NormalFormGame::new(id("s:r9"), vec![id("p0"), id("p1")], vec![la, lb], payoffs)
            .expect("valid game")
    }

    fn rev_edges(graph: &mut StrategyGraph) {
        let ne = graph.edges.len();
        graph.edges.reverse();
        for f in &mut graph.faces {
            for b in &mut f.boundary_edges {
                b.0 = ne - 1 - b.0;
            }
        }
    }

    #[test]
    fn r9_01_exact_kronecker_preserves_ties_at_extreme_scales_and_zero_eps() {
        let cases = [
            (1.0_f64, 0.0_f64),
            (1e10, 1e-12),
            (2.0_f64.powi(80), 1e-12),
            (2.0_f64.powi(200), 1e-12),
        ];
        for (scale, eps) in cases {
            let payoffs = [0.0, 0.0, 3.0, -9.0, -12.0, 5.0]
                .into_iter()
                .map(|x| vec![x * scale, 0.0])
                .collect();
            let mut g =
                build_strategy_graph(&game_2p(&["0", "1", "2"], &["0", "1"], payoffs)).expect("g");
            let cfg = GameAnalysisConfig {
                improvement_epsilon: eps,
                ..GameAnalysisConfig::default()
            };
            let r1 = analyze_strategy_graph(&g, &cfg).expect("r1");
            rev_edges(&mut g);
            let r2 = analyze_strategy_graph(&g, &cfg).expect("r2");
            assert_eq!(r1.potential_maxima, BTreeSet::from([2, 5]), "scale={scale}");
            assert_eq!(r2.potential_maxima, BTreeSet::from([2, 5]), "scale={scale}");
            assert_eq!(r1.pure_nash_equilibria, BTreeSet::from([2, 5]));
            assert_eq!(r1.local_potential_maxima, BTreeSet::from([2, 5]));
        }
    }

    #[test]
    fn r9_02_and_r9_05_exact_energy_overflow_returns_game_energy_error() {
        let m = f64::MAX.sqrt();
        for factor in [1e-8, 7e-9] {
            let x = factor * m;
            let payoffs = vec![
                vec![0.0, 0.0],
                vec![0.0, x],
                vec![0.0, 0.0],
                vec![m, 0.0],
                vec![x, x],
                vec![x, 0.0],
            ];
            let mut g =
                build_strategy_graph(&game_2p(&["0", "1"], &["0", "1", "2"], payoffs)).expect("g");
            let cfg = GameAnalysisConfig::default();
            for rev in [false, true] {
                if rev {
                    rev_edges(&mut g);
                }
                match analyze_strategy_graph(&g, &cfg) {
                    Err(CoreError::MalformedField { field, .. }) => {
                        assert_eq!(field, "game.energy", "factor={factor}");
                    }
                    other => {
                        panic!("expected game.energy overflow for factor={factor}, got {other:?}")
                    }
                }
            }
        }
    }

    #[test]
    fn r9_03_max_improvement_epsilon_never_produces_nan() {
        let game = NormalFormGame::new(
            id("s:r9_03"),
            vec![id("p0")],
            vec![vec!["0".to_owned(), "1".to_owned()]],
            vec![vec![0.0], vec![0.25]],
        )
        .expect("g");
        let cfg = GameAnalysisConfig {
            improvement_epsilon: f64::MAX,
            ..GameAnalysisConfig::default()
        };
        let rep =
            analyze_strategy_graph(&build_strategy_graph(&game).expect("g"), &cfg).expect("finite");
        assert_eq!(rep.potential_maxima, BTreeSet::from([0, 1]));
        assert_eq!(rep.local_potential_maxima, BTreeSet::from([0, 1]));
        assert!(rep.potentials.values().all(|v| v.is_finite()));
    }

    #[test]
    fn r9_04_tiny_gradient_beside_huge_curl_is_recovered_exactly() {
        let mp = 1e40_f64;
        let mut payoffs = Vec::with_capacity(8);
        for a in 0..2 {
            for b in 0..2 {
                let u0 = if a == b { mp } else { -mp };
                let u1 = -u0;
                for c in 0..2 {
                    payoffs.push(vec![u0, u1, c as f64]);
                }
            }
        }
        let labels = vec![vec!["0".to_owned(), "1".to_owned()]; 3];
        let game = NormalFormGame::new(
            id("s:r9_04"),
            vec![id("p0"), id("p1"), id("p2")],
            labels,
            payoffs,
        )
        .expect("g");
        let graph = build_strategy_graph(&game).expect("graph");
        let rep = analyze_strategy_graph(&graph, &GameAnalysisConfig::default()).expect("rep");
        assert_eq!(rep.potential_maxima, BTreeSet::from([1, 3, 5, 7]));
        assert_eq!(rep.local_potential_maxima, BTreeSet::from([1, 3, 5, 7]));
        assert!((rep.hodge.gradient_energy - 4.0).abs() == 0.0);
        for (edge, &g) in graph.edges.iter().zip(&rep.hodge.gradient_flow) {
            let expected = if edge.player_idx == 2 { 1.0 } else { 0.0 };
            assert_eq!(g, expected, "edge {}", edge.edge_id);
        }
    }
}
