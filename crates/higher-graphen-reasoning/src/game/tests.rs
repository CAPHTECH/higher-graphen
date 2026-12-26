use super::*;
use crate::obstruction::ObstructionType;
use higher_graphen_core::Id;
use std::collections::BTreeSet;

fn id(value: &str) -> Id {
    Id::new(value).expect("valid id")
}

fn two_player_game(
    space: &str,
    labels_a: &[&str],
    labels_b: &[&str],
    payoffs: Vec<Vec<f64>>,
) -> NormalFormGame {
    NormalFormGame::new(
        id(space),
        vec![id("player:0"), id("player:1")],
        vec![
            labels_a.iter().map(|s| (*s).to_owned()).collect(),
            labels_b.iter().map(|s| (*s).to_owned()).collect(),
        ],
        payoffs,
    )
    .expect("valid game")
}

fn p2(pairs: &[(f64, f64)]) -> Vec<Vec<f64>> {
    pairs.iter().map(|&(a, b)| vec![a, b]).collect()
}

fn prisoners_dilemma() -> NormalFormGame {
    let p = p2(&[(-1.0, -1.0), (-3.0, 0.0), (0.0, -3.0), (-2.0, -2.0)]);
    two_player_game("space:pd", &["C", "D"], &["C", "D"], p)
}

fn coordination_game() -> NormalFormGame {
    let p = p2(&[(2.0, 2.0), (0.0, 0.0), (0.0, 0.0), (1.0, 1.0)]);
    two_player_game("space:coord", &["A", "B"], &["A", "B"], p)
}

fn matching_pennies() -> NormalFormGame {
    let p = p2(&[(1.0, -1.0), (-1.0, 1.0), (-1.0, 1.0), (1.0, -1.0)]);
    two_player_game("space:mp", &["H", "T"], &["H", "T"], p)
}

fn rock_paper_scissors() -> NormalFormGame {
    let mat = [[0.0, -1.0, 1.0], [1.0, 0.0, -1.0], [-1.0, 1.0, 0.0]];
    let mut payoffs = Vec::with_capacity(9);
    for row in mat {
        for val in row {
            payoffs.push(vec![val, -val]);
        }
    }
    two_player_game("space:rps", &["R", "P", "S"], &["R", "P", "S"], payoffs)
}

fn cube_game(space: &str, f: impl Fn(usize, usize, usize) -> Vec<f64>) -> NormalFormGame {
    let mut entries = Vec::with_capacity(8);
    for idx in 0..8 {
        let (a, b, c) = ((idx >> 2) & 1, (idx >> 1) & 1, idx & 1);
        entries.push((vec![a, b, c], f(a, b, c)));
    }
    let labels = vec![vec!["0".to_owned(), "1".to_owned()]; 3];
    let ps = vec![id("p0"), id("p1"), id("p2")];
    NormalFormGame::from_profile_payoffs(id(space), ps, labels, entries).expect("valid 3p game")
}

fn three_player_potential_game() -> NormalFormGame {
    cube_game("space:3p_pot", |a, b, c| {
        vec![if a == b && b == c { 3.0 } else { 0.0 }; 3]
    })
}

fn assert_boundary_squared_zero(graph: &StrategyGraph) {
    for face in &graph.faces {
        let mut incident = std::collections::BTreeMap::<usize, i8>::new();
        for &(edge_idx, sign) in &face.boundary_edges {
            let edge = &graph.edges[edge_idx];
            *incident.entry(edge.to_idx).or_insert(0) += sign;
            *incident.entry(edge.from_idx).or_insert(0) -= sign;
        }
        assert!(
            incident.values().all(|&v| v == 0),
            "B1 * B2 != 0 for face {}",
            face.face_id
        );
    }
}

fn assert_sets(r: &GameAnalysisReport, nash: &[usize], max: &[usize], local: &[usize]) {
    let (n, m, l): (BTreeSet<_>, BTreeSet<_>, BTreeSet<_>) = (
        nash.iter().copied().collect(),
        max.iter().copied().collect(),
        local.iter().copied().collect(),
    );
    assert_eq!(r.pure_nash_equilibria, n);
    assert_eq!(r.potential_maxima, m);
    assert_eq!(r.local_potential_maxima, l);
}

#[test]
fn prisoners_dilemma_is_exact_potential_with_unique_nash_at_maximum() {
    let graph = build_strategy_graph(&prisoners_dilemma()).expect("graph");
    assert_eq!(
        (
            graph.profile_ids.len(),
            graph.edges.len(),
            graph.faces.len()
        ),
        (4, 4, 1)
    );
    assert_boundary_squared_zero(&graph);
    let r = analyze_strategy_graph(&graph, &GameAnalysisConfig::default()).expect("report");
    assert!(
        r.potential_closeness > 0.999999
            && r.hodge.curl_ratio < 1e-6
            && r.hodge.harmonic_ratio < 1e-6
    );
    assert_sets(&r, &[3], &[3], &[3]);
    assert!(r.best_response_cycles.is_empty() && r.obstructions.is_empty());
}

#[test]
fn coordination_game_has_two_nash_at_local_potential_maxima() {
    let r = analyze_game(&coordination_game()).expect("report");
    assert!(
        r.potential_closeness > 0.999999
            && r.hodge.curl_ratio < 1e-6
            && r.hodge.harmonic_ratio < 1e-6
    );
    assert_sets(&r, &[0, 3], &[0], &[0, 3]);
    assert!(r.best_response_cycles.is_empty() && r.obstructions.is_empty());
}

#[test]
fn matching_pennies_is_pure_curl_with_cycle_and_obstruction() {
    let game = matching_pennies();
    let r = analyze_game(&game).expect("report");
    assert!(
        r.potential_closeness < 1e-6
            && r.hodge.curl_ratio > 0.999999
            && r.hodge.harmonic_ratio < 1e-6
    );
    assert!(r.pure_nash_equilibria.is_empty() && r.best_response_cycles.len() == 1);
    let c = &r.best_response_cycles[0];
    assert_eq!(c.profile_indices.len(), 4);
    assert_cycle_is_best_response(&game, c, GameAnalysisConfig::default().improvement_epsilon);
    let obs = &r.obstructions[0];
    assert_eq!(r.obstructions.len(), 1);
    assert_eq!(
        obs.obstruction_type,
        ObstructionType::custom("no_pure_nash_equilibrium").expect("t")
    );
    assert!(
        obs.has_counterexample() && obs.requires_resolution() && obs.location_cell_ids.len() == 4
    );
}

#[test]
fn rock_paper_scissors_is_pure_curl_with_cycle_and_obstruction() {
    let game = rock_paper_scissors();
    let graph = build_strategy_graph(&game).expect("graph");
    assert_eq!(
        (
            graph.profile_ids.len(),
            graph.edges.len(),
            graph.faces.len()
        ),
        (9, 18, 9)
    );
    assert_boundary_squared_zero(&graph);
    let cfg = GameAnalysisConfig::default();
    let r = analyze_strategy_graph(&graph, &cfg).expect("report");
    assert!(
        r.potential_closeness < 1e-6
            && r.hodge.curl_ratio > 0.999999
            && r.hodge.harmonic_ratio < 1e-6
    );
    assert!(r.pure_nash_equilibria.is_empty() && !r.best_response_cycles.is_empty());
    for cycle in &r.best_response_cycles {
        assert_cycle_is_best_response(&game, cycle, cfg.improvement_epsilon);
    }
    assert_eq!(r.obstructions.len(), 1);
    assert_eq!(r, analyze_strategy_graph(&graph, &cfg).expect("repeat"));
}

#[test]
fn three_player_game_builds_cube_complex_and_matches_potential_maxima() {
    let graph = build_strategy_graph(&three_player_potential_game()).expect("graph");
    assert_eq!(
        (
            graph.profile_ids.len(),
            graph.edges.len(),
            graph.faces.len()
        ),
        (8, 12, 6)
    );
    assert_boundary_squared_zero(&graph);
    let r = analyze_strategy_graph(&graph, &GameAnalysisConfig::default()).expect("report");
    assert!(
        r.potential_closeness > 0.999999 && r.hodge.curl_ratio < 1e-6 && r.obstructions.is_empty()
    );
    assert_sets(&r, &[0, 7], &[0, 7], &[0, 7]);
}

#[test]
fn zero_flow_game_handles_division_by_zero_cleanly() {
    let game = two_player_game(
        "space:const",
        &["A", "B"],
        &["A", "B"],
        vec![vec![5.0, 5.0]; 4],
    );
    let report = analyze_game(&game).expect("report");
    assert_eq!(report.total_flow_energy, 0.0);
    assert_eq!(report.potential_closeness, 1.0);
    assert!(report.potential_closeness.is_finite());
    assert_eq!(report.hodge.curl_ratio, 0.0);
    assert_eq!(report.pure_nash_equilibria, BTreeSet::from([0, 1, 2, 3]));
    assert!(report.obstructions.is_empty());
}

#[test]
fn validation_rejects_invalid_dimensions_and_payoffs() {
    let a = || vec!["A".to_owned()];
    let ab = || vec!["A".to_owned(), "B".to_owned()];
    let bad_new = |p: Vec<Id>, l: Vec<Vec<String>>, t: Vec<Vec<f64>>| {
        assert!(NormalFormGame::new(id("s"), p, l, t).is_err());
    };
    let bad_from = |p: Vec<Id>, l: Vec<Vec<String>>, e: Vec<(Vec<usize>, Vec<f64>)>| {
        assert!(NormalFormGame::from_profile_payoffs(id("s"), p, l, e).is_err());
    };
    bad_new(vec![], vec![], vec![]);
    bad_new(vec![id("p0"), id("p1")], vec![a()], vec![]);
    bad_new(vec![id("p0")], vec![ab()], vec![vec![f64::NAN], vec![1.0]]);
    bad_new(vec![id("p0")], vec![a()], vec![vec![1.0, 2.0]]);
    bad_from(
        vec![id("p0")],
        vec![ab()],
        vec![(vec![0], vec![1.0]), (vec![0], vec![2.0])],
    );
    bad_from(vec![id("p0")], vec![ab()], vec![(vec![0], vec![1.0])]);
    bad_from(vec![id("p0")], vec![a()], vec![(vec![1], vec![1.0])]);
}

#[test]
fn three_player_cyclic_game_emits_obstruction_and_cycle_witness() {
    let s = |k: bool| if k { 1.0 } else { -1.0 };
    let game = cube_game("space:3p_cyc", |a, b, c| {
        vec![s(a == b), s(b == c), s(c != a)]
    });
    let report = analyze_game(&game).expect("report");
    let sum = report.hodge.gradient_ratio + report.hodge.curl_ratio + report.hodge.harmonic_ratio;
    assert!(
        (sum - 1.0).abs() < 1e-6
            && report.potential_closeness > 0.0
            && report.potential_closeness < 1.0
    );
    assert!(report.hodge.curl_ratio > 0.0 && report.pure_nash_equilibria.is_empty());
    let eps = GameAnalysisConfig::default().improvement_epsilon;
    assert!(!report.best_response_cycles.is_empty());
    for cycle in &report.best_response_cycles {
        assert_cycle_is_best_response(&game, cycle, eps);
    }
    assert_eq!(report.obstructions.len(), 1);
}

fn scale_game(game: &NormalFormGame, factor: f64) -> NormalFormGame {
    let payoffs = game
        .payoffs
        .iter()
        .map(|r| r.iter().map(|&v| v * factor).collect())
        .collect();
    NormalFormGame::new(
        game.space_id.clone(),
        game.player_ids.clone(),
        game.strategy_labels.clone(),
        payoffs,
    )
    .expect("scaled game")
}

fn assert_cycle_is_best_response(game: &NormalFormGame, cycle: &BestResponseCycle, eps: f64) {
    let len = cycle.profile_indices.len();
    assert!(
        len >= 2
            && cycle.profile_ids.len() == len
            && cycle.deviating_players.len() == len
            && cycle.step_gains.len() == len
    );
    assert_eq!(
        cycle
            .profile_indices
            .iter()
            .copied()
            .collect::<BTreeSet<_>>()
            .len(),
        len
    );
    let dims = game.dimensions();
    let profiles: Vec<Vec<usize>> = (0..game.profile_count())
        .map(|idx| flat_to_profile(idx, &dims))
        .collect();
    let mut gain_sum = 0.0;
    for k in 0..len {
        let (f, t, p) = (
            cycle.profile_indices[k],
            cycle.profile_indices[(k + 1) % len],
            cycle.deviating_players[k],
        );
        verify_single_best_response_step(
            game,
            &profiles[f],
            &profiles[t],
            p,
            cycle.step_gains[k],
            eps,
        );
        gain_sum += cycle.step_gains[k];
    }
    assert!((gain_sum - cycle.total_gain).abs() <= 1e-12 * gain_sum.max(1.0));
}

fn flat_to_profile(mut flat: usize, dims: &[usize]) -> Vec<usize> {
    let mut out = vec![0usize; dims.len()];
    for i in (0..dims.len()).rev() {
        out[i] = flat % dims[i];
        flat /= dims[i];
    }
    out
}

fn verify_single_best_response_step(
    game: &NormalFormGame,
    from: &[usize],
    to: &[usize],
    player: usize,
    reported_gain: f64,
    eps: f64,
) {
    assert_ne!(from[player], to[player]);
    for i in 0..from.len() {
        if i != player {
            assert_eq!(from[i], to[i]);
        }
    }
    let base_u = game.payoff(from).expect("from payoff")[player];
    let next_u = game.payoff(to).expect("to payoff")[player];
    let actual_gain = next_u - base_u;
    assert!((actual_gain - reported_gain).abs() <= 1e-12 * actual_gain.abs().max(1.0));
    assert!(actual_gain > eps);
    let mut max_gain = actual_gain;
    for s in 0..game.strategy_labels[player].len() {
        let mut alt = from.to_vec();
        alt[player] = s;
        let g = game.payoff(&alt).expect("alt payoff")[player] - base_u;
        if g > max_gain {
            max_gain = g;
        }
    }
    assert!(actual_gain + eps >= max_gain);
}

#[test]
fn scale_invariance_holds_for_tiny_and_huge_payoffs() {
    for scale in [1e-10, 1e10] {
        let mp = analyze_game(&scale_game(&matching_pennies(), scale)).expect("mp");
        assert!(
            mp.hodge_converged && mp.potential_closeness < 1e-6 && mp.hodge.curl_ratio > 0.999999
        );
        assert!(mp.pure_nash_equilibria.is_empty() && !mp.best_response_cycles.is_empty());
        assert_eq!(mp.obstructions.len(), 1);
        let co = analyze_game(&scale_game(&coordination_game(), scale)).expect("coord");
        assert!(
            co.hodge_converged && co.potential_closeness > 0.999999 && co.hodge.curl_ratio < 1e-6
        );
        assert_sets(&co, &[0, 3], &[0], &[0, 3]);
    }
}

#[test]
fn unconverged_hodge_solve_fails_closed() {
    // 2x3x4 game has distinct pair curl eigenvalues (5, 6, 7), needing > 1 CG iteration.
    let mut payoffs = vec![vec![0.0; 3]; 24];
    payoffs[0] = vec![10.0, -3.0, 7.0];
    payoffs[5] = vec![-7.0, 11.0, -2.0];
    payoffs[14] = vec![5.0, 2.0, -9.0];
    let l = |n: usize| (0..n).map(|i| i.to_string()).collect::<Vec<_>>();
    let game = NormalFormGame::new(
        id("s:u"),
        vec![id("p0"), id("p1"), id("p2")],
        vec![l(2), l(3), l(4)],
        payoffs,
    )
    .expect("3p");
    let cfg = GameAnalysisConfig {
        max_iterations: 1,
        tolerance: 1e-12,
        ..GameAnalysisConfig::default()
    };
    assert!(analyze_game_with_config(&game, &cfg).is_err());
    let ok = analyze_game_with_config(
        &game,
        &GameAnalysisConfig {
            max_iterations: 200,
            ..cfg
        },
    )
    .expect("ok");
    assert!(ok.hodge_converged && ok.hodge.curl_ratio > 0.0);
}

#[test]
fn strategy_graph_validation_rejects_incomplete_and_tampered_graphs() {
    let base = build_strategy_graph(&prisoners_dilemma()).expect("pd graph");
    let cfg = GameAnalysisConfig::default();
    let mut missing_edge = base.clone();
    missing_edge.edges.pop();
    assert!(analyze_strategy_graph(&missing_edge, &cfg).is_err());
    let mut dup_pid = base.clone();
    dup_pid.profile_ids[1] = dup_pid.profile_ids[0].clone();
    assert!(analyze_strategy_graph(&dup_pid, &cfg).is_err());
    let no_edges = StrategyGraph {
        space_id: id("space:bad"),
        num_players: 1,
        profile_ids: vec![id("p:0"), id("p:1")],
        profiles: vec![vec![0], vec![1]],
        edges: vec![],
        faces: vec![],
    };
    assert!(analyze_strategy_graph(&no_edges, &cfg).is_err());

    let mut bad_sign = base.clone();
    bad_sign.faces[0].boundary_edges[0].1 = -1;
    assert!(analyze_strategy_graph(&bad_sign, &GameAnalysisConfig::default()).is_err());
}

#[test]
fn overflow_payoff_deltas_energies_and_allocations_fail_closed() {
    let p = p2(&[(-f64::MAX, 0.0), (0.0, 0.0), (f64::MAX, 0.0), (0.0, 0.0)]);
    assert!(
        build_strategy_graph(&two_player_game("space:inf", &["A", "B"], &["A", "B"], p)).is_err()
    );
    assert!(analyze_game(&scale_game(&matching_pennies(), 1e200)).is_err());
    let players: Vec<Id> = (0..63).map(|i| id(&format!("p{i}"))).collect();
    let labels = vec![vec!["0".to_owned(), "1".to_owned()]; 63];
    assert!(NormalFormGame::from_profile_payoffs(id("s:b"), players, labels, vec![]).is_err());
    assert!(
        build_strategy_graph(&one_player_game("s:100k", id("p0"), vec![0.0; 100_000])).is_err()
    );
}

#[test]
fn validate_rejects_huge_num_players_non_bijective_ids_order_and_non_integrable_deltas() {
    let cfg = GameAnalysisConfig::default();
    let huge = StrategyGraph {
        space_id: id("s:h"),
        num_players: usize::MAX,
        profile_ids: vec![id("p:0")],
        profiles: vec![vec![0]],
        edges: vec![],
        faces: vec![],
    };
    assert!(analyze_strategy_graph(&huge, &cfg).is_err());
    let mut reused = build_strategy_graph(&prisoners_dilemma()).expect("pd");
    for e in &mut reused.edges {
        e.player_id = id("player:0");
    }
    assert!(analyze_strategy_graph(&reused, &cfg).is_err());
    let mut unordered = build_strategy_graph(&prisoners_dilemma()).expect("pd");
    unordered.profiles.swap(0, 1);
    unordered.profile_ids.swap(0, 1);
    assert!(analyze_strategy_graph(&unordered, &cfg).is_err());
    let mut bad_tri =
        build_strategy_graph(&one_player_game("s:tri", id("p0"), vec![0.0, 1.0, 2.0]))
            .expect("tri");
    bad_tri.edges[1].payoff_delta = -1.0;
    assert!(analyze_strategy_graph(&bad_tri, &cfg).is_err());
}

#[test]
fn potential_maxima_respects_small_gaps_without_forced_tolerance_floor() {
    assert_sets(
        &analyze_game(&one_player_game(
            "s:gap",
            id("p0"),
            vec![0.0, 1.0, 1.0 + 5e-9],
        ))
        .expect("r"),
        &[2],
        &[2],
        &[2],
    );
}

#[test]
fn exact_potential_ties_are_preserved_without_ridge_bias() {
    let check = |sp: &str, s: f64, v: [f64; 4], exp: &[usize], ka: &str, kb: &str| {
        let p = v.into_iter().map(|x| vec![x * s; 2]).collect();
        let r = analyze_game(&two_player_game(sp, &["0", "1"], &["0", "1"], p)).expect("r");
        assert_eq!(r.potentials[&id(ka)], r.potentials[&id(kb)]);
        assert_sets(&r, exp, exp, exp);
    };
    check(
        "s:ci",
        1.0,
        [1.0, 1.0, 0.0, -1.0],
        &[0, 1],
        "profile:0_0",
        "profile:0_1",
    );
    for s in [1e-10, 1e10] {
        check(
            "s:sc",
            s,
            [1.0, 1.0, 0.0, -3.0],
            &[0, 1],
            "profile:0_0",
            "profile:0_1",
        );
    }
    check(
        "s:dg",
        1e10,
        [1.0, 0.0, 0.0, 1.0],
        &[0, 3],
        "profile:0_0",
        "profile:1_1",
    );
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
    assert!(se.contains(cyc), "{se}");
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

fn reverse_edges_and_faces(graph: &mut StrategyGraph) {
    let ne = graph.edges.len();
    graph.edges.reverse();
    for f in &mut graph.faces {
        for b in &mut f.boundary_edges {
            b.0 = ne - 1 - b.0;
        }
    }
}

fn assert_rev_invariant(game: &NormalFormGame, nash: &[usize], max: &[usize]) {
    let cfg = GameAnalysisConfig::default();
    let mut g = build_strategy_graph(game).expect("g");
    let r1 = analyze_strategy_graph(&g, &cfg).expect("r1");
    reverse_edges_and_faces(&mut g);
    let r2 = analyze_strategy_graph(&g, &cfg).expect("r2");
    for r in [&r1, &r2] {
        assert_sets(r, nash, max, nash);
    }
    assert_eq!(r1.pure_nash_profile_ids, r2.pure_nash_profile_ids);
    assert!(r1
        .potentials
        .iter()
        .all(|(k, &v)| v.to_bits() == r2.potentials[k].to_bits()));
}

#[test]
fn zero_delta_ties_invariant_to_bfs_and_edge_order() {
    // 2^-18 is representable at 2e10, yielding an exact zero-curl common-interest tie.
    let v = -1e10 - 2.0_f64.powi(-18);
    let c1 = (
        p2(&[(0.0, 0.0), (1e10, 1e10), (v, v), (1e10, 1e10)]),
        [1, 3],
        "profile:0_1",
    );
    let c2 = (
        p2(&[(0.0, 0.0), (v, v), (1e10, 1e10), (1e10, 1e10)]),
        [2, 3],
        "profile:1_0",
    );
    let cfg = GameAnalysisConfig::default();
    for (p, exp, ka) in [c1, c2] {
        let mut g = build_strategy_graph(&two_player_game("space:r5", &["0", "1"], &["0", "1"], p))
            .expect("g");
        let e = BTreeSet::from(exp);
        for rev in [false, true] {
            if rev {
                reverse_edges_and_faces(&mut g);
            }
            let r = analyze_strategy_graph(&g, &cfg).expect("rep");
            assert_eq!(r.potentials[&id(ka)], r.potentials[&id("profile:1_1")]);
            assert_eq!(
                (
                    &r.pure_nash_equilibria,
                    &r.potential_maxima,
                    &r.local_potential_maxima
                ),
                (&e, &e, &e)
            );
        }
    }
    let (m, h) = (1e10_f64, 2.0_f64.powi(-19));
    let ps = [0.0, 0.0, m, m - 10.0 * h, m - 10.0 * h, m + h]
        .into_iter()
        .map(|x| vec![x, 0.0])
        .collect();
    let pt = [0.0, m, m - 10.0 * h, 0.0, m - 10.0 * h, m + h]
        .into_iter()
        .map(|x| vec![0.0, x])
        .collect();
    assert_rev_invariant(
        &two_player_game("s:r7", &["0", "1", "2"], &["0", "1"], ps),
        &[2, 5],
        &[5],
    );
    assert_rev_invariant(
        &two_player_game("s:r7", &["0", "1"], &["0", "1", "2"], pt),
        &[1, 5],
        &[5],
    );
}

fn one_player_game(space: &str, pid: Id, vals: Vec<f64>) -> NormalFormGame {
    let labels = (0..vals.len()).map(|i| i.to_string()).collect();
    let payoffs = vals.into_iter().map(|v| vec![v]).collect();
    NormalFormGame::new(id(space), vec![pid], vec![labels], payoffs).expect("valid 1p")
}

#[test]
fn lifted_budget_rejects_long_player_id_payload() {
    let pid = Id::new("p".repeat(4096)).expect("valid long id");
    assert!(build_strategy_graph(&one_player_game("space:lp", pid, vec![0.0; 1000])).is_err());
}

#[test]
fn large_single_player_fiber_validates_log_linearly() {
    let mut g = build_strategy_graph(&one_player_game(
        "space:f500",
        id("p0"),
        (0..500).map(|i| i as f64).collect(),
    ))
    .expect("g");
    assert!(super::validate::validate_strategy_graph(&g).is_ok());
    g.edges
        .iter_mut()
        .find(|e| e.from_idx == 200 && e.to_idx == 400)
        .expect("e")
        .payoff_delta += 1.0;
    assert!(super::validate::validate_strategy_graph(&g).is_err());
}

#[test]
fn subnormal_energy_does_not_underflow_to_zero() {
    let r = analyze_game(&one_player_game(
        "space:sub",
        id("p0"),
        vec![0.0, 0.0, 0.0, 1e-162],
    ))
    .expect("r");
    assert!(
        r.total_flow_energy > 0.0
            && r.total_flow_energy.is_finite()
            && r.potential_closeness > 0.999999
    );
}

#[test]
fn serde_roundtrip_and_deny_unknown_fields() {
    let game = matching_pennies();
    let report = analyze_game(&game).expect("report");
    let g_back: NormalFormGame =
        serde_json::from_str(&serde_json::to_string(&game).expect("sg")).expect("dg");
    let r_back: GameAnalysisReport =
        serde_json::from_str(&serde_json::to_string(&report).expect("sr")).expect("dr");
    assert_eq!((g_back, r_back), (game, report));
    let bad = serde_json::json!({"max_iterations": 100, "tolerance": 1e-8, "improvement_epsilon": 1e-12, "extra": true});
    assert!(serde_json::from_value::<GameAnalysisConfig>(bad).is_err());
}
