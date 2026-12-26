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
    assert!(cycle.step_gains.iter().all(|&g| g > 0.0));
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
    assert_eq!(report.obstructions.len(), 1);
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
