//! Unit tests for bounded reachability, Karp-Miller coverability, starvation,
//! forbidden markings, capacity soundness, and Obstruction conversions.

use super::*;
use crate::obstruction::ObstructionType;
use higher_graphen_core::{Confidence, Id, Provenance, Severity, SourceKind, SourceRef};
use std::collections::BTreeMap;

fn id(value: &str) -> Id {
    Id::new(value).expect("valid id")
}

fn provenance() -> Provenance {
    Provenance::new(
        SourceRef::new(SourceKind::Document),
        Confidence::new(0.95).expect("confidence"),
    )
}

fn obs_context() -> PetriObstructionContext {
    PetriObstructionContext::new(id("space-petri"), "petri-check", provenance()).expect("ctx")
}

fn deadlock_net() -> PetriNet {
    let places = vec![
        Place::new(id("lock_a")),
        Place::new(id("lock_b")),
        Place::new(id("p1_done")),
        Place::new(id("p1_hold_a")),
        Place::new(id("p1_init")),
        Place::new(id("p2_done")),
        Place::new(id("p2_hold_b")),
        Place::new(id("p2_init")),
    ];
    let transitions = vec![
        Transition::new(id("t1_get_a")),
        Transition::new(id("t1_get_b")),
        Transition::new(id("t2_get_a")),
        Transition::new(id("t2_get_b")),
    ];
    let initial = BTreeMap::from([
        (id("lock_a"), 1),
        (id("lock_b"), 1),
        (id("p1_init"), 1),
        (id("p2_init"), 1),
    ]);
    PetriNet::new(id("net-deadlock"), places, transitions, initial)
        .expect("net")
        .with_pre_arc(id("p1_init"), id("t1_get_a"), 1)
        .expect("arc")
        .with_pre_arc(id("lock_a"), id("t1_get_a"), 1)
        .expect("arc")
        .with_post_arc(id("p1_hold_a"), id("t1_get_a"), 1)
        .expect("arc")
        .with_pre_arc(id("p1_hold_a"), id("t1_get_b"), 1)
        .expect("arc")
        .with_pre_arc(id("lock_b"), id("t1_get_b"), 1)
        .expect("arc")
        .with_post_arc(id("p1_done"), id("t1_get_b"), 1)
        .expect("arc")
        .with_pre_arc(id("p2_init"), id("t2_get_b"), 1)
        .expect("arc")
        .with_pre_arc(id("lock_b"), id("t2_get_b"), 1)
        .expect("arc")
        .with_post_arc(id("p2_hold_b"), id("t2_get_b"), 1)
        .expect("arc")
        .with_pre_arc(id("p2_hold_b"), id("t2_get_a"), 1)
        .expect("arc")
        .with_pre_arc(id("lock_a"), id("t2_get_a"), 1)
        .expect("arc")
        .with_post_arc(id("p2_done"), id("t2_get_a"), 1)
        .expect("arc")
}

fn unbounded_net() -> PetriNet {
    let places = vec![
        Place::new(id("p_buf")),
        Place::new(id("p_gen")),
        Place::new(id("p_unused")),
    ];
    let transitions = vec![
        Transition::new(id("t_spawn")),
        Transition::new(id("t_starved")),
    ];
    let initial = BTreeMap::from([(id("p_gen"), 1), (id("p_buf"), 0), (id("p_unused"), 0)]);
    PetriNet::new(id("net-unbounded"), places, transitions, initial)
        .expect("net")
        .with_pre_arc(id("p_gen"), id("t_spawn"), 1)
        .expect("arc")
        .with_post_arc(id("p_gen"), id("t_spawn"), 1)
        .expect("arc")
        .with_post_arc(id("p_buf"), id("t_spawn"), 1)
        .expect("arc")
        .with_pre_arc(id("p_unused"), id("t_starved"), 1)
        .expect("arc")
}

#[test]
fn capacity_constrained_place_is_never_promoted_to_omega() {
    let net = PetriNet::new(
        id("net-cap-1"),
        vec![Place::new(id("p")).with_capacity(1)],
        vec![Transition::new(id("produce"))],
        BTreeMap::from([(id("p"), 0)]),
    )
    .expect("net")
    .with_post_arc(id("p"), id("produce"), 1)
    .expect("arc");
    let rule = ForbiddenMarkingRule::new(
        id("rule-impossible"),
        "Exceeds capacity 1",
        BTreeMap::from([(id("p"), 2)]),
    )
    .expect("rule");
    let opts = CoverabilityOptions::new().with_forbidden_rule(rule);

    let cov = analyze_coverability(&net, &opts).expect("coverability");
    let reach = explore_bounded_reachability(&net, &opts).expect("reachability");
    assert_eq!(cov.status, CoverabilityStatus::Complete);
    assert!(cov.unbounded_places.is_empty());
    assert!(cov.forbidden_witnesses.is_empty());
    assert_eq!(cov.max_observed_tokens[&id("p")], ExtendedToken::Finite(1));
    assert_eq!(cov.deadlocks.len(), 1);
    assert_eq!(cov.deadlocks[0].trace, vec![id("produce")]);
    assert!(cov.deadlocks[0].is_exact);
    assert_eq!(cov.deadlocks, reach.deadlocks);
    assert_eq!(cov.forbidden_witnesses, reach.forbidden_witnesses);
}

#[test]
fn mixed_capacity_and_unbounded_net_accelerates_only_uncapacitated_place() {
    let net = PetriNet::new(
        id("net-mixed-cap"),
        vec![
            Place::new(id("p_cap")).with_capacity(1),
            Place::new(id("p_unb")),
        ],
        vec![Transition::new(id("t_set")), Transition::new(id("t_clr"))],
        BTreeMap::from([(id("p_cap"), 0), (id("p_unb"), 0)]),
    )
    .expect("net")
    .with_post_arc(id("p_cap"), id("t_set"), 1)
    .expect("arc")
    .with_post_arc(id("p_unb"), id("t_set"), 1)
    .expect("arc")
    .with_pre_arc(id("p_cap"), id("t_clr"), 1)
    .expect("arc");

    let cov = analyze_coverability(&net, &CoverabilityOptions::new()).expect("coverability");
    assert_eq!(cov.status, CoverabilityStatus::Complete);
    assert!(cov.unbounded_places.contains_key(&id("p_unb")));
    assert!(!cov.unbounded_places.contains_key(&id("p_cap")));
    assert_eq!(
        cov.max_observed_tokens[&id("p_cap")],
        ExtendedToken::Finite(1)
    );
    assert_eq!(cov.max_observed_tokens[&id("p_unb")], ExtendedToken::Omega);
}

#[test]
fn detects_deadlock_and_witness_trace_replays_cleanly() {
    let net = deadlock_net();
    let report = analyze_coverability(&net, &CoverabilityOptions::new()).expect("coverability");
    assert_eq!(report.status, CoverabilityStatus::Complete);

    let first_deadlock = report
        .deadlocks
        .iter()
        .find(|w| w.trace == vec![id("t1_get_a"), id("t2_get_b")])
        .expect("mutual lock deadlock witness");
    assert!(first_deadlock.is_exact);
    assert_eq!(first_deadlock.witness_kind, WitnessKind::Executable);

    let replay = net
        .replay_from_initial(&first_deadlock.trace)
        .expect("replay witness");
    assert!(net
        .enabled_transitions(&replay.final_marking)
        .expect("enabled")
        .is_empty());
    assert_eq!(
        Some(replay.final_marking),
        first_deadlock.marking.to_finite()
    );

    let obstructions = coverability_report_to_obstructions(&net, &report, &obs_context())
        .expect("convert obstructions");
    let dl_obs = obstructions
        .iter()
        .find(|o| o.obstruction_type == ObstructionType::ConstraintUnsatisfied)
        .expect("deadlock obstruction");
    assert_eq!(dl_obs.severity, Severity::High);
    assert!(dl_obs.has_counterexample());
}

#[test]
fn bounded_reachability_finds_shortest_deadlock_trace() {
    let net = deadlock_net();
    let report =
        explore_bounded_reachability(&net, &CoverabilityOptions::new()).expect("reachability");
    assert_eq!(report.status, CoverabilityStatus::Complete);
    assert!(!report.truncated);
    assert_eq!(report.deadlocks[0].trace.len(), 2);
}

#[test]
fn detects_omega_unbounded_and_marks_symbolic_forbidden_witness() {
    let net = unbounded_net();
    let rule = ForbiddenMarkingRule::new(
        id("rule-overflow"),
        "Buffer accumulation exceeded 5 tokens",
        BTreeMap::from([(id("p_buf"), 5)]),
    )
    .expect("rule");
    let options = CoverabilityOptions::new()
        .with_forbidden_rule(rule)
        .with_starvation_threshold(id("p_unused"), 1);

    let report = analyze_coverability(&net, &options).expect("coverability");
    assert_eq!(report.status, CoverabilityStatus::Complete);
    let pump = &report.unbounded_places[&id("p_buf")];
    assert_eq!(pump.pump_trace, vec![id("t_spawn")]);
    assert!(pump.concrete_pump_verified);
    assert!(report.dead_transitions.contains(&id("t_starved")));
    assert_eq!(report.starvation_findings.len(), 2);

    let witness = report
        .forbidden_witnesses
        .iter()
        .find(|w| w.rule_id == id("rule-overflow"))
        .expect("forbidden witness");
    assert!(witness.matched_by_omega);
    assert_eq!(witness.witness_kind, WitnessKind::SymbolicAccelerated);
    assert!(witness.executable_trace.is_none());
    assert_eq!(witness.symbolic_path, vec![id("t_spawn")]);

    let obstructions =
        coverability_report_to_obstructions(&net, &report, &obs_context()).expect("obstructions");
    let forbidden_obs = obstructions
        .iter()
        .find(|o| o.obstruction_type == ObstructionType::InvariantViolation)
        .expect("forbidden obstruction");
    assert_eq!(forbidden_obs.severity, Severity::Critical);
    let assignments = &forbidden_obs
        .counterexample
        .as_ref()
        .expect("ce")
        .assignments;
    assert_eq!(assignments["trace_kind"], "symbolic_accelerated");
    assert!(!assignments.contains_key("executable_trace"));
}

#[test]
fn truncated_exploration_suppresses_definitive_starvation() {
    let net = PetriNet::new(
        id("net-chain"),
        vec![
            Place::new(id("p0")),
            Place::new(id("p1")),
            Place::new(id("p2")),
        ],
        vec![Transition::new(id("t1")), Transition::new(id("t2"))],
        BTreeMap::from([(id("p0"), 1)]),
    )
    .expect("net")
    .with_pre_arc(id("p0"), id("t1"), 1)
    .expect("arc")
    .with_post_arc(id("p1"), id("t1"), 1)
    .expect("arc")
    .with_pre_arc(id("p1"), id("t2"), 1)
    .expect("arc")
    .with_post_arc(id("p2"), id("t2"), 1)
    .expect("arc");

    let opts = CoverabilityOptions::new()
        .with_max_depth(0)
        .with_starvation_threshold(id("p1"), 1);
    let report = analyze_coverability(&net, &opts).expect("coverability");
    assert!(report.truncated);
    assert_eq!(report.status, CoverabilityStatus::Truncated);
    assert!(report.dead_transitions.is_empty());
    assert!(report.starvation_findings.is_empty());

    let starvation = find_starvation(&net, &opts).expect("starvation");
    assert!(starvation.truncated);
    assert!(starvation.findings.is_empty());

    let obstructions =
        coverability_report_to_obstructions(&net, &report, &obs_context()).expect("obstructions");
    assert!(obstructions
        .iter()
        .all(|o| o.obstruction_type != ObstructionType::UncoveredRegion));
}

#[test]
fn overflow_during_exploration_returns_error_not_deadlock() {
    let net = PetriNet::new(
        id("net-overflow-explore"),
        vec![Place::new(id("p"))],
        vec![Transition::new(id("t_inc"))],
        BTreeMap::from([(id("p"), u64::MAX)]),
    )
    .expect("net")
    .with_post_arc(id("p"), id("t_inc"), 1)
    .expect("arc");
    assert!(explore_bounded_reachability(&net, &CoverabilityOptions::new()).is_err());
    assert!(analyze_coverability(&net, &CoverabilityOptions::new()).is_err());
}

#[test]
fn convenience_helpers_and_option_validation_work() {
    let net = unbounded_net();
    let opts = CoverabilityOptions::new();
    assert!(find_deadlocks(&net, &opts).expect("deadlocks").is_empty());
    assert!(find_unbounded_places(&net, &opts)
        .expect("unbounded")
        .contains_key(&id("p_buf")));
    let starvation = find_starvation(&net, &opts).expect("starvation");
    assert!(!starvation.truncated);
    assert!(!starvation.findings.is_empty());

    let bad_rule = ForbiddenMarkingRule::new(
        id("rule-bad"),
        "Unknown place",
        BTreeMap::from([(id("no_such_place"), 1)]),
    )
    .expect("rule");
    assert!(check_forbidden_markings(&net, vec![bad_rule], &opts).is_err());
    assert!(analyze_coverability(&net, &CoverabilityOptions::new().with_max_nodes(0)).is_err());
    assert!(ForbiddenMarkingRule::new(id("empty"), " ", BTreeMap::new()).is_err());
}

#[test]
fn truncation_reports_incomplete_status() {
    let net = deadlock_net();
    let opts = CoverabilityOptions::new().with_max_depth(1);
    let report = analyze_coverability(&net, &opts).expect("coverability");
    assert_eq!(report.status, CoverabilityStatus::Truncated);
    assert!(report.truncated);
}

#[test]
fn coverability_report_roundtrips_serde_and_rejects_unknown_fields() {
    let net = unbounded_net();
    let report = analyze_coverability(&net, &CoverabilityOptions::new()).expect("coverability");
    let json = serde_json::to_string(&report).expect("serialize");
    let decoded: CoverabilityReport = serde_json::from_str(&json).expect("deserialize");
    assert_eq!(decoded, report);

    let bad_json = r#"{"tokens": {}, "unexpected": true}"#;
    assert!(serde_json::from_str::<Marking>(bad_json).is_err());
}
