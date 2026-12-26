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

fn prisoners_dilemma() -> NormalFormGame {
    // Profiles: (C,C), (C,D), (D,C), (D,D)
    two_player_game(
        "space:pd",
        &["C", "D"],
        &["C", "D"],
        vec![
            vec![-1.0, -1.0],
            vec![-3.0, 0.0],
            vec![0.0, -3.0],
            vec![-2.0, -2.0],
        ],
    )
}

fn coordination_game() -> NormalFormGame {
    // Profiles: (A,A), (A,B), (B,A), (B,B)
    two_player_game(
        "space:coord",
        &["A", "B"],
        &["A", "B"],
        vec![
            vec![2.0, 2.0],
            vec![0.0, 0.0],
            vec![0.0, 0.0],
            vec![1.0, 1.0],
        ],
    )
}

fn matching_pennies() -> NormalFormGame {
    // Profiles: (H,H), (H,T), (T,H), (T,T)
    two_player_game(
        "space:mp",
        &["H", "T"],
        &["H", "T"],
        vec![
            vec![1.0, -1.0],
            vec![-1.0, 1.0],
            vec![-1.0, 1.0],
            vec![1.0, -1.0],
        ],
    )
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

fn three_player_potential_game() -> NormalFormGame {
    // Common-interest coordination game: Phi(a,b,c) = 3 if a==b==c else 0.
    let mut entries = Vec::new();
    for a in 0..2 {
        for b in 0..2 {
            for c in 0..2 {
                let u = if a == b && b == c { 3.0 } else { 0.0 };
                entries.push((vec![a, b, c], vec![u, u, u]));
            }
        }
    }
    NormalFormGame::from_profile_payoffs(
        id("space:3p_pot"),
        vec![id("p0"), id("p1"), id("p2")],
        vec![
            vec!["0".to_owned(), "1".to_owned()],
            vec!["0".to_owned(), "1".to_owned()],
            vec!["0".to_owned(), "1".to_owned()],
        ],
        entries,
    )
    .expect("valid 3-player game")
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

#[test]
fn prisoners_dilemma_is_exact_potential_with_unique_nash_at_maximum() {
    let game = prisoners_dilemma();
    let graph = build_strategy_graph(&game).expect("graph");
    assert_eq!(graph.profile_ids.len(), 4);
    assert_eq!(graph.edges.len(), 4);
    assert_eq!(graph.faces.len(), 1);
    assert_boundary_squared_zero(&graph);

    let report = analyze_strategy_graph(&graph, &GameAnalysisConfig::default()).expect("report");
    assert!(report.potential_closeness > 0.999999);
    assert!(report.hodge.curl_ratio < 1e-6);
    assert!(report.hodge.harmonic_ratio < 1e-6);
    assert_eq!(report.pure_nash_equilibria, BTreeSet::from([3]));
    assert_eq!(report.potential_maxima, BTreeSet::from([3]));
    assert_eq!(report.local_potential_maxima, report.pure_nash_equilibria);
    assert!(report.best_response_cycles.is_empty());
    assert!(report.obstructions.is_empty());
}

#[test]
fn coordination_game_has_two_nash_at_local_potential_maxima() {
    let game = coordination_game();
    let report = analyze_game(&game).expect("report");
    assert!(report.potential_closeness > 0.999999);
    assert!(report.hodge.curl_ratio < 1e-6);
    assert!(report.hodge.harmonic_ratio < 1e-6);
    assert_eq!(report.potential_maxima, BTreeSet::from([0]));
    assert_eq!(report.pure_nash_equilibria, BTreeSet::from([0, 3]));
    assert_eq!(report.local_potential_maxima, report.pure_nash_equilibria);
    assert!(report.best_response_cycles.is_empty());
    assert!(report.obstructions.is_empty());
}

#[test]
fn matching_pennies_is_pure_curl_with_cycle_and_obstruction() {
    let game = matching_pennies();
    let report = analyze_game(&game).expect("report");
    assert!(report.potential_closeness < 1e-6);
    assert!(report.hodge.curl_ratio > 0.999999);
    assert!(report.hodge.harmonic_ratio < 1e-6);
    assert!(report.pure_nash_equilibria.is_empty());
    assert_eq!(report.best_response_cycles.len(), 1);
    let cycle = &report.best_response_cycles[0];
    assert_eq!(cycle.profile_indices.len(), 4);
    assert_cycle_is_best_response(
        &game,
        cycle,
        GameAnalysisConfig::default().improvement_epsilon,
    );
    assert_eq!(report.obstructions.len(), 1);
    let obs = &report.obstructions[0];
    assert_eq!(
        obs.obstruction_type,
        ObstructionType::custom("no_pure_nash_equilibrium").expect("type")
    );
    assert!(obs.has_counterexample());
    assert!(obs.requires_resolution());
    assert_eq!(obs.location_cell_ids.len(), 4);
}

#[test]
fn rock_paper_scissors_is_pure_curl_with_cycle_and_obstruction() {
    let game = rock_paper_scissors();
    let graph = build_strategy_graph(&game).expect("graph");
    assert_eq!(graph.profile_ids.len(), 9);
    assert_eq!(graph.edges.len(), 18);
    assert_eq!(graph.faces.len(), 9);
    assert_boundary_squared_zero(&graph);

    let report = analyze_strategy_graph(&graph, &GameAnalysisConfig::default()).expect("report");
    assert!(report.potential_closeness < 1e-6);
    assert!(report.hodge.curl_ratio > 0.999999);
    assert!(report.hodge.harmonic_ratio < 1e-6);
    assert!(report.pure_nash_equilibria.is_empty());
    assert!(!report.best_response_cycles.is_empty());
    let eps = GameAnalysisConfig::default().improvement_epsilon;
    for cycle in &report.best_response_cycles {
        assert_cycle_is_best_response(&game, cycle, eps);
    }
    assert_eq!(report.obstructions.len(), 1);
    let r2 = analyze_strategy_graph(&graph, &GameAnalysisConfig::default()).expect("repeat");
    assert_eq!(report, r2);
}

#[test]
fn three_player_game_builds_cube_complex_and_matches_potential_maxima() {
    let game = three_player_potential_game();
    let graph = build_strategy_graph(&game).expect("graph");
    // 2^3 = 8 profiles, 12 cube edges, 6 cube square faces.
    assert_eq!(graph.profile_ids.len(), 8);
    assert_eq!(graph.edges.len(), 12);
    assert_eq!(graph.faces.len(), 6);
    assert_boundary_squared_zero(&graph);

    let report = analyze_strategy_graph(&graph, &GameAnalysisConfig::default()).expect("report");
    assert!(report.potential_closeness > 0.999999);
    assert!(report.hodge.curl_ratio < 1e-6);
    assert_eq!(report.pure_nash_equilibria, BTreeSet::from([0, 7]));
    assert_eq!(report.potential_maxima, BTreeSet::from([0, 7]));
    assert_eq!(report.local_potential_maxima, report.pure_nash_equilibria);
    assert!(report.obstructions.is_empty());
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
    let no_players = NormalFormGame::new(id("s"), vec![], vec![], vec![]);
    assert!(no_players.is_err());

    let wrong_label_count = NormalFormGame::new(
        id("s"),
        vec![id("p0"), id("p1")],
        vec![vec!["A".to_owned()]],
        vec![],
    );
    assert!(wrong_label_count.is_err());

    let non_finite = NormalFormGame::new(
        id("s"),
        vec![id("p0")],
        vec![vec!["A".to_owned(), "B".to_owned()]],
        vec![vec![f64::NAN], vec![1.0]],
    );
    assert!(non_finite.is_err());

    let wrong_payoff_len = NormalFormGame::new(
        id("s"),
        vec![id("p0")],
        vec![vec!["A".to_owned()]],
        vec![vec![1.0, 2.0]],
    );
    assert!(wrong_payoff_len.is_err());

    let duplicate_profile = NormalFormGame::from_profile_payoffs(
        id("s"),
        vec![id("p0")],
        vec![vec!["A".to_owned(), "B".to_owned()]],
        vec![(vec![0], vec![1.0]), (vec![0], vec![2.0])],
    );
    assert!(duplicate_profile.is_err());

    let missing_profile = NormalFormGame::from_profile_payoffs(
        id("s"),
        vec![id("p0")],
        vec![vec!["A".to_owned(), "B".to_owned()]],
        vec![(vec![0], vec![1.0])],
    );
    assert!(missing_profile.is_err());

    let out_of_bounds = NormalFormGame::from_profile_payoffs(
        id("s"),
        vec![id("p0")],
        vec![vec!["A".to_owned()]],
        vec![(vec![1], vec![1.0])],
    );
    assert!(out_of_bounds.is_err());
}

#[test]
fn three_player_cyclic_game_emits_obstruction_and_cycle_witness() {
    // Odd matching ring: p0 matches p1, p1 matches p2, p2 mismatches p0.
    let mut entries = Vec::new();
    for a in 0..2 {
        for b in 0..2 {
            for c in 0..2 {
                let u0 = if a == b { 1.0 } else { -1.0 };
                let u1 = if b == c { 1.0 } else { -1.0 };
                let u2 = if c != a { 1.0 } else { -1.0 };
                entries.push((vec![a, b, c], vec![u0, u1, u2]));
            }
        }
    }
    let game = NormalFormGame::from_profile_payoffs(
        id("space:3p_cyc"),
        vec![id("p0"), id("p1"), id("p2")],
        vec![
            vec!["0".to_owned(), "1".to_owned()],
            vec!["0".to_owned(), "1".to_owned()],
            vec!["0".to_owned(), "1".to_owned()],
        ],
        entries,
    )
    .expect("valid 3-player cyclic game");
    let report = analyze_game(&game).expect("report");
    let ratio_sum =
        report.hodge.gradient_ratio + report.hodge.curl_ratio + report.hodge.harmonic_ratio;
    assert!((ratio_sum - 1.0).abs() < 1e-6, "ratio_sum = {ratio_sum}");
    assert!(report.potential_closeness > 0.0 && report.potential_closeness < 1.0);
    assert!(report.hodge.curl_ratio > 0.0);
    assert!(report.pure_nash_equilibria.is_empty());
    assert!(!report.best_response_cycles.is_empty());
    let eps = GameAnalysisConfig::default().improvement_epsilon;
    for cycle in &report.best_response_cycles {
        assert_cycle_is_best_response(&game, cycle, eps);
    }
    assert_eq!(report.obstructions.len(), 1);
}

fn scale_game(game: &NormalFormGame, factor: f64) -> NormalFormGame {
    let payoffs = game
        .payoffs
        .iter()
        .map(|row| row.iter().map(|&v| v * factor).collect())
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
    assert!(len >= 2);
    assert_eq!(cycle.profile_ids.len(), len);
    assert_eq!(cycle.deviating_players.len(), len);
    assert_eq!(cycle.step_gains.len(), len);
    let unique: BTreeSet<usize> = cycle.profile_indices.iter().copied().collect();
    assert_eq!(unique.len(), len);
    let dims = game.dimensions();
    let profiles: Vec<Vec<usize>> = (0..game.profile_count())
        .map(|idx| flat_to_profile(idx, &dims))
        .collect();
    let mut gain_sum = 0.0;
    for k in 0..len {
        let from_idx = cycle.profile_indices[k];
        let to_idx = cycle.profile_indices[(k + 1) % len];
        let p = cycle.deviating_players[k];
        verify_single_best_response_step(
            game,
            &profiles[from_idx],
            &profiles[to_idx],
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
        let mp = scale_game(&matching_pennies(), scale);
        let mp_rep = analyze_game(&mp).expect("scaled mp");
        assert!(mp_rep.hodge_converged);
        assert!(
            mp_rep.potential_closeness < 1e-6,
            "scale={scale}, got {}",
            mp_rep.potential_closeness
        );
        assert!(mp_rep.hodge.curl_ratio > 0.999999);
        assert!(mp_rep.pure_nash_equilibria.is_empty());
        assert!(!mp_rep.best_response_cycles.is_empty());
        assert_eq!(mp_rep.obstructions.len(), 1);

        let coord = scale_game(&coordination_game(), scale);
        let coord_rep = analyze_game(&coord).expect("scaled coord");
        assert!(coord_rep.hodge_converged);
        assert!(coord_rep.potential_closeness > 0.999999);
        assert!(coord_rep.hodge.curl_ratio < 1e-6);
        assert_eq!(coord_rep.pure_nash_equilibria, BTreeSet::from([0, 3]));
        assert_eq!(coord_rep.potential_maxima, BTreeSet::from([0]));
        assert_eq!(coord_rep.local_potential_maxima, BTreeSet::from([0, 3]));
    }
}

#[test]
fn unconverged_hodge_solve_fails_closed() {
    let game = two_player_game(
        "space:unconv",
        &["A", "B"],
        &["A", "B"],
        vec![
            vec![0.0, 0.0],
            vec![0.0, 0.0],
            vec![0.0, 0.0],
            vec![1.0, 1.0],
        ],
    );
    let cfg = GameAnalysisConfig {
        max_iterations: 1,
        tolerance: 1e-10,
        improvement_epsilon: 1e-12,
    };
    let err = analyze_game_with_config(&game, &cfg);
    assert!(err.is_err(), "expected unconverged solve to fail closed");
    let ok = analyze_game_with_config(
        &game,
        &GameAnalysisConfig {
            max_iterations: 50,
            ..cfg
        },
    )
    .expect("converged solve");
    assert!(ok.hodge_converged);
    assert!(ok.potential_closeness > 0.999999);
}

#[test]
fn strategy_graph_validation_rejects_incomplete_and_tampered_graphs() {
    let base = build_strategy_graph(&prisoners_dilemma()).expect("pd graph");
    let mut missing_edge = base.clone();
    missing_edge.edges.pop();
    assert!(analyze_strategy_graph(&missing_edge, &GameAnalysisConfig::default()).is_err());

    let mut dup_pid = base.clone();
    dup_pid.profile_ids[1] = dup_pid.profile_ids[0].clone();
    assert!(analyze_strategy_graph(&dup_pid, &GameAnalysisConfig::default()).is_err());

    let two_profiles_no_edges = StrategyGraph {
        space_id: id("space:bad"),
        num_players: 1,
        profile_ids: vec![id("p:0"), id("p:1")],
        profiles: vec![vec![0], vec![1]],
        edges: vec![],
        faces: vec![],
    };
    assert!(
        analyze_strategy_graph(&two_profiles_no_edges, &GameAnalysisConfig::default()).is_err()
    );

    let mut bad_sign = base.clone();
    bad_sign.faces[0].boundary_edges[0].1 = -1;
    assert!(analyze_strategy_graph(&bad_sign, &GameAnalysisConfig::default()).is_err());
}

#[test]
fn overflow_payoff_deltas_energies_and_allocations_fail_closed() {
    let inf_delta = two_player_game(
        "space:inf_delta",
        &["A", "B"],
        &["A", "B"],
        vec![
            vec![-f64::MAX, 0.0],
            vec![0.0, 0.0],
            vec![f64::MAX, 0.0],
            vec![0.0, 0.0],
        ],
    );
    assert!(build_strategy_graph(&inf_delta).is_err());

    let huge_energy = scale_game(&matching_pennies(), 1e200);
    assert!(analyze_game(&huge_energy).is_err());

    let players: Vec<Id> = (0..63).map(|i| id(&format!("p{i}"))).collect();
    let labels = vec![vec!["0".to_owned(), "1".to_owned()]; 63];
    assert!(
        NormalFormGame::from_profile_payoffs(id("space:big"), players, labels, vec![]).is_err()
    );

    // 1 player with 100,000 strategies has a small table (~3.2 MB) but ~5e9 lifted edges.
    let one_big = NormalFormGame::new(
        id("space:many_edges"),
        vec![id("p0")],
        vec![(0..100_000).map(|i| i.to_string()).collect()],
        vec![vec![0.0]; 100_000],
    )
    .expect("payoff table fits");
    assert!(build_strategy_graph(&one_big).is_err());
}

#[test]
fn validate_rejects_huge_num_players_non_bijective_ids_order_and_non_integrable_deltas() {
    let huge_players = StrategyGraph {
        space_id: id("space:huge"),
        num_players: usize::MAX,
        profile_ids: vec![id("p:0")],
        profiles: vec![vec![0]],
        edges: vec![],
        faces: vec![],
    };
    assert!(analyze_strategy_graph(&huge_players, &GameAnalysisConfig::default()).is_err());

    let mut reused_pid = build_strategy_graph(&prisoners_dilemma()).expect("pd graph");
    for edge in &mut reused_pid.edges {
        edge.player_id = id("player:0");
    }
    assert!(analyze_strategy_graph(&reused_pid, &GameAnalysisConfig::default()).is_err());

    let mut unordered = build_strategy_graph(&prisoners_dilemma()).expect("pd graph");
    unordered.profiles.swap(0, 1);
    unordered.profile_ids.swap(0, 1);
    assert!(analyze_strategy_graph(&unordered, &GameAnalysisConfig::default()).is_err());

    let tri = NormalFormGame::new(
        id("space:tri"),
        vec![id("p0")],
        vec![vec!["0".to_owned(), "1".to_owned(), "2".to_owned()]],
        vec![vec![0.0], vec![1.0], vec![2.0]],
    )
    .expect("valid 1p game");
    let mut non_integrable = build_strategy_graph(&tri).expect("tri graph");
    non_integrable.edges[1].payoff_delta = -1.0; // 0->2 = -1 while 0->1 = 1, 1->2 = 1
    assert!(analyze_strategy_graph(&non_integrable, &GameAnalysisConfig::default()).is_err());
}

#[test]
fn potential_maxima_respects_small_gaps_without_forced_tolerance_floor() {
    let game = NormalFormGame::new(
        id("space:gap"),
        vec![id("p0")],
        vec![vec!["0".to_owned(), "1".to_owned(), "2".to_owned()]],
        vec![vec![0.0], vec![1.0], vec![1.0 + 5e-9]],
    )
    .expect("valid gap game");
    let report = analyze_game(&game).expect("report");
    assert_eq!(report.pure_nash_equilibria, BTreeSet::from([2]));
    assert_eq!(report.potential_maxima, BTreeSet::from([2]));
    assert_eq!(report.local_potential_maxima, BTreeSet::from([2]));
}

#[test]
fn exact_potential_ties_are_preserved_without_ridge_bias() {
    let game = two_player_game(
        "space:tie_ci",
        &["A0", "A1"],
        &["B0", "B1"],
        vec![
            vec![1.0, 1.0],
            vec![1.0, 1.0],
            vec![0.0, 0.0],
            vec![-1.0, -1.0],
        ],
    );
    let report = analyze_game(&game).expect("report");
    let p0 = report.potentials[&id("profile:0_0")];
    let p1 = report.potentials[&id("profile:0_1")];
    assert!((p0 - p1).abs() < 1e-14, "p0={p0}, p1={p1}");
    assert_eq!(report.pure_nash_equilibria, BTreeSet::from([0, 1]));
    assert_eq!(report.potential_maxima, BTreeSet::from([0, 1]));
    assert_eq!(report.local_potential_maxima, BTreeSet::from([0, 1]));
}

#[test]
fn scaled_exact_potential_ties_are_preserved() {
    for scale in [1e-10, 1e10] {
        let payoffs = vec![1.0, 1.0, 0.0, -3.0]
            .into_iter()
            .map(|v| vec![v * scale, v * scale])
            .collect();
        let game = two_player_game("space:tie_scaled", &["A0", "A1"], &["B0", "B1"], payoffs);
        let report = analyze_game(&game).expect("report");
        let p0 = report.potentials[&id("profile:0_0")];
        let p1 = report.potentials[&id("profile:0_1")];
        assert_eq!(p0, p1, "scale={scale}: p0={p0}, p1={p1}");
        assert_eq!(report.pure_nash_equilibria, BTreeSet::from([0, 1]));
        assert_eq!(report.potential_maxima, BTreeSet::from([0, 1]));
        assert_eq!(report.local_potential_maxima, BTreeSet::from([0, 1]));
    }
    let diag = two_player_game(
        "space:tie_diag",
        &["A0", "A1"],
        &["B0", "B1"],
        vec![
            vec![1e10, 1e10],
            vec![0.0, 0.0],
            vec![0.0, 0.0],
            vec![1e10, 1e10],
        ],
    );
    let rep = analyze_game(&diag).expect("diag report");
    assert_eq!(rep.pure_nash_equilibria, BTreeSet::from([0, 3]));
    assert_eq!(rep.potential_maxima, BTreeSet::from([0, 3]));
    assert_eq!(rep.local_potential_maxima, BTreeSet::from([0, 3]));
}

#[test]
fn integrability_rejects_large_reference_non_reference_cycle() {
    let base_deltas = [
        (0, 1, 1e10),
        (0, 2, 1e10),
        (0, 3, 1e10),
        (1, 2, 1.0),
        (2, 3, 1.0),
        (1, 3, -1.0),
    ];
    for shift in 0..4usize {
        let mut edges = Vec::new();
        for (a, b, d) in base_deltas {
            let (ra, rb) = ((a + shift) % 4, (b + shift) % 4);
            let (from_idx, to_idx, payoff_delta) = if ra < rb { (ra, rb, d) } else { (rb, ra, -d) };
            edges.push(DeviationEdge {
                edge_id: id(&format!("e:{from_idx}->{to_idx}")),
                from_idx,
                to_idx,
                player_idx: 0,
                player_id: id("p0"),
                payoff_delta,
            });
        }
        let graph = StrategyGraph {
            space_id: id("space:r4_02"),
            num_players: 1,
            profile_ids: (0..4).map(|i| id(&format!("p:{i}"))).collect(),
            profiles: (0..4).map(|i| vec![i]).collect(),
            edges,
            faces: vec![],
        };
        assert!(analyze_strategy_graph(&graph, &GameAnalysisConfig::default()).is_err());
    }
}

#[test]
fn lifted_budget_rejects_long_player_id_payload() {
    let long_pid = Id::new("p".repeat(4096)).expect("valid long id");
    let game = NormalFormGame::new(
        id("space:long_pid"),
        vec![long_pid],
        vec![(0..1000).map(|i| i.to_string()).collect()],
        vec![vec![0.0]; 1000],
    )
    .expect("payoff table fits");
    assert!(build_strategy_graph(&game).is_err());
}

#[test]
fn large_single_player_fiber_validates_linearly() {
    let n = 500usize;
    let game = NormalFormGame::new(
        id("space:fiber_500"),
        vec![id("p0")],
        vec![(0..n).map(|i| i.to_string()).collect()],
        (0..n).map(|i| vec![i as f64]).collect(),
    )
    .expect("valid 500-strategy game");
    let mut graph = build_strategy_graph(&game).expect("graph fits budget");
    assert!(super::validate::validate_strategy_graph(&graph).is_ok());
    // Tamper a non-reference edge (from_idx = 200 > 0) and verify rejection.
    let bad_edge = graph
        .edges
        .iter_mut()
        .find(|e| e.from_idx == 200 && e.to_idx == 400)
        .expect("edge 200->400");
    bad_edge.payoff_delta += 1.0;
    assert!(super::validate::validate_strategy_graph(&graph).is_err());
}

#[test]
fn subnormal_energy_does_not_underflow_to_zero() {
    // 1-player 4-strategy game: 3 edges of delta 1e-162 -> exact energy 3e-324 (~5e-324 subnormal).
    let game = NormalFormGame::new(
        id("space:subnormal"),
        vec![id("p0")],
        vec![vec![
            "0".to_owned(),
            "1".to_owned(),
            "2".to_owned(),
            "3".to_owned(),
        ]],
        vec![vec![0.0], vec![0.0], vec![0.0], vec![1e-162]],
    )
    .expect("valid subnormal game");
    let report = analyze_game(&game).expect("report");
    assert!(report.total_flow_energy > 0.0);
    assert!(report.total_flow_energy.is_finite());
    assert!(report.potential_closeness > 0.999999);
}

#[test]
fn serde_roundtrip_and_deny_unknown_fields() {
    let game = matching_pennies();
    let report = analyze_game(&game).expect("report");

    let game_json = serde_json::to_string(&game).expect("serialize game");
    let game_back: NormalFormGame = serde_json::from_str(&game_json).expect("deserialize game");
    assert_eq!(game, game_back);

    let report_json = serde_json::to_string(&report).expect("serialize report");
    let report_back: GameAnalysisReport =
        serde_json::from_str(&report_json).expect("deserialize report");
    assert_eq!(report, report_back);

    let bad_json = serde_json::json!({
        "max_iterations": 100,
        "tolerance": 1e-8,
        "improvement_epsilon": 1e-12,
        "extra_field": true
    });
    assert!(serde_json::from_value::<GameAnalysisConfig>(bad_json).is_err());
}
