//! Double-double (`~106`-bit) arithmetic and exact Shewchuk summation for game Hodge analysis.

use super::model::StrategyGraph;
use super::validate::connected_components;
use std::cmp::Ordering;

/// Two-limb double-double floating-point number (`self.0 + self.1`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Dd(pub(crate) f64, pub(crate) f64);

impl Dd {
    pub(crate) const ZERO: Self = Self(0.0, 0.0);

    pub(crate) fn from_f64(v: f64) -> Self {
        Self(v, 0.0)
    }

    pub(crate) fn to_f64(self) -> f64 {
        self.0
    }

    pub(crate) fn is_finite(self) -> bool {
        self.0.is_finite() && self.1.is_finite()
    }

    pub(crate) fn add(self, rhs: Self) -> Self {
        let (s1, s2) = two_sum(self.0, rhs.0);
        let (t1, t2) = two_sum(self.1, rhs.1);
        let (vh, vl) = quick_two_sum(s1, s2 + t1);
        let (hi, lo) = quick_two_sum(vh, t2 + vl);
        Self(hi, lo)
    }

    pub(crate) fn sub(self, rhs: Self) -> Self {
        self.add(Self(-rhs.0, -rhs.1))
    }

    pub(crate) fn mul(self, rhs: Self) -> Self {
        let (p1, mut p2) = two_prod(self.0, rhs.0);
        p2 += self.0 * rhs.1 + self.1 * rhs.0;
        let (hi, lo) = quick_two_sum(p1, p2);
        Self(hi, lo)
    }

    pub(crate) fn div(self, rhs: Self) -> Self {
        let q1 = self.0 / rhs.0;
        let r = self.sub(rhs.mul(Self(q1, 0.0)));
        let q2 = r.0 / rhs.0;
        let r2 = r.sub(rhs.mul(Self(q2, 0.0)));
        let q3 = r2.0 / rhs.0;
        let (s1, s2) = quick_two_sum(q1, q2);
        Self(s1, s2).add(Self(q3, 0.0))
    }

    pub(crate) fn cmp_dd(self, other: Self) -> Ordering {
        self.0
            .total_cmp(&other.0)
            .then_with(|| self.1.total_cmp(&other.1))
    }
}

fn two_sum(a: f64, b: f64) -> (f64, f64) {
    let s = a + b;
    let bb = s - a;
    let e = (a - (s - bb)) + (b - bb);
    (s, e)
}

fn quick_two_sum(a: f64, b: f64) -> (f64, f64) {
    let s = a + b;
    let e = b - (s - a);
    (s, e)
}

fn two_prod(a: f64, b: f64) -> (f64, f64) {
    let p = a * b;
    let e = a.mul_add(b, -p);
    (p, e)
}

/// Exact Shewchuk grow-expansion accumulator for cancellation-free energy summation.
#[derive(Default)]
struct ExactSum {
    partials: Vec<f64>,
}

impl ExactSum {
    fn push(&mut self, mut x: f64) {
        let mut keep = 0usize;
        for i in 0..self.partials.len() {
            let (s, e) = two_sum(x, self.partials[i]);
            if e != 0.0 {
                self.partials[keep] = e;
                keep += 1;
            }
            x = s;
        }
        self.partials.truncate(keep);
        if x != 0.0 {
            self.partials.push(x);
        }
    }

    fn finish(self) -> f64 {
        self.partials.into_iter().fold(0.0, |acc, v| acc + v)
    }
}

/// Computes squared L2 energy in canonical edge order using exact summation.
pub(crate) fn canon_energy(canon: &[usize], values: &[f64]) -> f64 {
    let mut sum = ExactSum::default();
    for &ei in canon {
        let v = values[ei];
        sum.push(v * v);
    }
    sum.finish()
}

/// Computes divergence `B_1 f` in canonical edge order using double-double arithmetic.
pub(crate) fn compute_b1_dd(
    nv: usize,
    graph: &StrategyGraph,
    canon: &[usize],
    flow: &[Dd],
) -> Vec<Dd> {
    let mut div = vec![Dd::ZERO; nv];
    for &ei in canon {
        let e = &graph.edges[ei];
        div[e.to_idx] = div[e.to_idx].add(flow[ei]);
        div[e.from_idx] = div[e.from_idx].sub(flow[ei]);
    }
    div
}

fn apply_laplacian_dd(nv: usize, graph: &StrategyGraph, canon: &[usize], phi: &[Dd]) -> Vec<Dd> {
    let mut y = vec![Dd::ZERO; nv];
    for &ei in canon {
        let e = &graph.edges[ei];
        let g = phi[e.to_idx].sub(phi[e.from_idx]);
        y[e.to_idx] = y[e.to_idx].add(g);
        y[e.from_idx] = y[e.from_idx].sub(g);
    }
    y
}

fn dot_dd(a: &[Dd], b: &[Dd]) -> Dd {
    a.iter()
        .zip(b)
        .fold(Dd::ZERO, |acc, (&x, &y)| acc.add(x.mul(y)))
}

fn project_zero_mean_dd(values: &mut [Dd], components: &[Vec<usize>]) {
    for members in components {
        if members.is_empty() {
            continue;
        }
        let sum = members
            .iter()
            .fold(Dd::ZERO, |acc, &idx| acc.add(values[idx]));
        let mean = sum.div(Dd::from_f64(members.len() as f64));
        for &idx in members {
            values[idx] = values[idx].sub(mean);
        }
    }
}

/// Solves `B_1 B_1^T phi = rhs` on the zero-mean subspace in double-double precision.
pub(crate) fn solve_zero_mean_laplacian_dd(
    graph: &StrategyGraph,
    canon: &[usize],
    rhs: &[Dd],
    max_iterations: usize,
    tolerance: f64,
) -> (Vec<Dd>, usize, f64) {
    let nv = graph.profile_ids.len();
    let components = connected_components(nv, graph);
    let mut r = rhs.to_vec();
    project_zero_mean_dd(&mut r, &components);
    let rhs_norm = dot_dd(&r, &r).to_f64().max(0.0).sqrt().max(1.0);
    let loose_tol = tolerance * rhs_norm;
    let target_tol = loose_tol.min(1e-28 * rhs_norm);
    let mut x = vec![Dd::ZERO; nv];
    let mut p = r.clone();
    let mut rs_old = dot_dd(&r, &r);
    let mut iters = 0usize;
    for _ in 0..max_iterations {
        if rs_old.to_f64().max(0.0).sqrt() <= target_tol {
            break;
        }
        let Some(rs_new) = cg_step_dd(graph, canon, &components, &mut x, &mut r, &mut p, rs_old)
        else {
            break;
        };
        iters += 1;
        let res = rs_new.to_f64().max(0.0).sqrt();
        if res <= target_tol || (rs_new.cmp_dd(rs_old) != Ordering::Less && res <= loose_tol) {
            break;
        }
        let beta = rs_new.div(rs_old);
        for (pi, &ri) in p.iter_mut().zip(&r) {
            *pi = ri.add(beta.mul(*pi));
        }
        rs_old = rs_new;
    }
    project_zero_mean_dd(&mut x, &components);
    let lx = apply_laplacian_dd(nv, graph, canon, &x);
    let mut r_true: Vec<Dd> = rhs.iter().zip(&lx).map(|(&b, &y)| b.sub(y)).collect();
    project_zero_mean_dd(&mut r_true, &components);
    (x, iters, dot_dd(&r_true, &r_true).to_f64().max(0.0).sqrt())
}

fn cg_step_dd(
    graph: &StrategyGraph,
    canon: &[usize],
    components: &[Vec<usize>],
    x: &mut [Dd],
    r: &mut [Dd],
    p: &mut [Dd],
    rs_old: Dd,
) -> Option<Dd> {
    let ap = apply_laplacian_dd(graph.profile_ids.len(), graph, canon, p);
    let denom = dot_dd(p, &ap);
    if !denom.is_finite() || denom.cmp_dd(Dd::ZERO) != Ordering::Greater {
        return None;
    }
    let alpha = rs_old.div(denom);
    for i in 0..x.len() {
        x[i] = x[i].add(alpha.mul(p[i]));
        r[i] = r[i].sub(alpha.mul(ap[i]));
    }
    project_zero_mean_dd(r, components);
    Some(dot_dd(r, r))
}

#[cfg(test)]
mod tests {
    use super::super::hodge::{analyze_strategy_graph, GameAnalysisConfig};
    use super::super::model::{build_strategy_graph, DeviationEdge, NormalFormGame, StrategyGraph};
    use higher_graphen_core::Id;
    use std::collections::BTreeSet;

    fn id(s: &str) -> Id {
        Id::new(s).expect("id")
    }

    fn game_2p(la: &[&str], lb: &[&str], payoffs: Vec<Vec<f64>>) -> NormalFormGame {
        let la = la.iter().map(|s| (*s).to_owned()).collect();
        let lb = lb.iter().map(|s| (*s).to_owned()).collect();
        NormalFormGame::new(id("s:r8"), vec![id("p0"), id("p1")], vec![la, lb], payoffs)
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

    fn check_rev_exact(game: &NormalFormGame, nash: &[usize], max: &[usize]) {
        let cfg = GameAnalysisConfig::default();
        let mut g = build_strategy_graph(game).expect("g");
        let r1 = analyze_strategy_graph(&g, &cfg).expect("r1");
        rev_edges(&mut g);
        let r2 = analyze_strategy_graph(&g, &cfg).expect("r2");
        let (ns, ms): (BTreeSet<_>, BTreeSet<_>) = (
            nash.iter().copied().collect(),
            max.iter().copied().collect(),
        );
        for r in [&r1, &r2] {
            assert_eq!(r.pure_nash_equilibria, ns);
            assert_eq!(r.potential_maxima, ms);
            assert_eq!(r.local_potential_maxima, ns);
        }
        assert!(r1
            .potentials
            .iter()
            .all(|(k, &v)| v.to_bits() == r2.potentials[k].to_bits()));
        assert_eq!(
            r1.total_flow_energy.to_bits(),
            r2.total_flow_energy.to_bits()
        );
        assert_eq!(
            r1.hodge.gradient_energy.to_bits(),
            r2.hodge.gradient_energy.to_bits()
        );
        assert_eq!(
            r1.hodge.curl_energy.to_bits(),
            r2.hodge.curl_energy.to_bits()
        );
        assert_eq!(
            r1.hodge.harmonic_energy.to_bits(),
            r2.hodge.harmonic_energy.to_bits()
        );
    }

    #[test]
    fn r8_01_dd_preserves_exact_projection_tie_and_r8_03_r6_matrix() {
        let r8 = [0.0, 0.0, 3e10, -9e10, -12e10, 5e10]
            .into_iter()
            .map(|x| vec![x, 0.0])
            .collect();
        check_rev_exact(
            &game_2p(&["0", "1", "2"], &["0", "1"], r8),
            &[2, 5],
            &[2, 5],
        );
        let (m, h) = (1e10_f64, 2.0_f64.powi(-19));
        let r6 = [0.0, 0.0, m, m + 2.0 * h, m + h, m + h]
            .into_iter()
            .map(|x| vec![x, 0.0])
            .collect();
        check_rev_exact(&game_2p(&["0", "1", "2"], &["0", "1"], r6), &[3, 4], &[3]);
    }

    #[test]
    fn r8_02_canonical_compensated_energy_overflow_is_order_invariant() {
        let m = f64::MAX.sqrt();
        let x = 1e-8 * m;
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
        let e1 = analyze_strategy_graph(&g, &cfg).expect_err("canon overflow");
        rev_edges(&mut g);
        let e2 = analyze_strategy_graph(&g, &cfg).expect_err("rev overflow");
        assert_eq!(format!("{e1}"), format!("{e2}"));
    }

    #[test]
    fn r8_03_unequal_parallel_class_deltas_fail_cardinal_check() {
        let pairs = [(0, 1), (0, 2), (0, 3), (1, 2), (1, 3), (2, 3)];
        let ds = [0.0, 1.0, 2.0, 1.5, 2.0, 1.0];
        let edges = pairs
            .iter()
            .zip(ds)
            .map(|(&(f, t), d)| DeviationEdge {
                edge_id: id(&format!("e:{f}->{t}")),
                from_idx: f,
                to_idx: t,
                player_idx: 0,
                player_id: id("p0"),
                payoff_delta: d,
            })
            .collect();
        let g = StrategyGraph {
            space_id: id("s:par"),
            num_players: 1,
            profile_ids: (0..4).map(|i| id(&format!("p:{i}"))).collect(),
            profiles: (0..4).map(|i| vec![i]).collect(),
            edges,
            faces: vec![],
        };
        let err = format!(
            "{}",
            analyze_strategy_graph(&g, &GameAnalysisConfig::default()).unwrap_err()
        );
        assert!(
            err.contains("non-integrable unilateral payoff deltas"),
            "{err}"
        );
    }
}
