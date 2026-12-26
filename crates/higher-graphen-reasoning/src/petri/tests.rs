//! Unit tests for Petri net modeling, firing semantics, and exact P/T-invariants.

use super::*;
use higher_graphen_core::Id;
use proptest::prelude::*;
use std::collections::BTreeMap;

fn id(value: &str) -> Id {
    Id::new(value).expect("valid id")
}

fn marking(entries: &[(&str, u64)]) -> Marking {
    Marking::new(entries.iter().map(|&(k, v)| (id(k), v)).collect())
}

fn int_weights(entries: &[(&str, i128)]) -> BTreeMap<Id, i128> {
    entries.iter().map(|&(k, v)| (id(k), v)).collect()
}

fn rat_weights(entries: &[(&str, i128, i128)]) -> BTreeMap<Id, Rational> {
    entries
        .iter()
        .map(|&(k, n, d)| (id(k), Rational::new(n, d).expect("valid rational")))
        .collect()
}

/// Mutual-exclusion / resource-pool net:
/// `p_free` (1) -> `t_acquire` -> `p_busy` (0) -> `t_release` -> `p_free`
/// Plus a work queue `p_ready` (2) -> `t_acquire` -> `p_done` (0).
fn resource_pool_net() -> PetriNet {
    let places = vec![
        Place::new(id("p_busy")),
        Place::new(id("p_done")),
        Place::new(id("p_free")),
        Place::new(id("p_ready")),
    ];
    let transitions = vec![
        Transition::new(id("t_acquire")),
        Transition::new(id("t_release")),
    ];
    let initial = BTreeMap::from([
        (id("p_busy"), 0),
        (id("p_done"), 0),
        (id("p_free"), 1),
        (id("p_ready"), 2),
    ]);
    PetriNet::new(id("net-resource-pool"), places, transitions, initial)
        .expect("create net")
        .with_pre_arc(id("p_free"), id("t_acquire"), 1)
        .expect("arc")
        .with_pre_arc(id("p_ready"), id("t_acquire"), 1)
        .expect("arc")
        .with_post_arc(id("p_busy"), id("t_acquire"), 1)
        .expect("arc")
        .with_pre_arc(id("p_busy"), id("t_release"), 1)
        .expect("arc")
        .with_post_arc(id("p_free"), id("t_release"), 1)
        .expect("arc")
        .with_post_arc(id("p_done"), id("t_release"), 1)
        .expect("arc")
}

/// Cyclic producer/consumer net with a true T-invariant `t_produce=1, t_consume=1`.
fn cyclic_net() -> PetriNet {
    let places = vec![Place::new(id("p_buf")), Place::new(id("p_idle"))];
    let transitions = vec![
        Transition::new(id("t_consume")),
        Transition::new(id("t_produce")),
    ];
    let initial = BTreeMap::from([(id("p_buf"), 0), (id("p_idle"), 1)]);
    PetriNet::new(id("net-cyclic"), places, transitions, initial)
        .expect("create net")
        .with_pre_arc(id("p_idle"), id("t_produce"), 1)
        .expect("arc")
        .with_post_arc(id("p_buf"), id("t_produce"), 1)
        .expect("arc")
        .with_pre_arc(id("p_buf"), id("t_consume"), 1)
        .expect("arc")
        .with_post_arc(id("p_idle"), id("t_consume"), 1)
        .expect("arc")
}

/// Weighted batch net: `t_batch` takes 3 tokens of `p_raw` to make 1 token of `p_pack`,
/// testing exact rational P-invariant `(1/3, 1)` -> primitive integer `(1, 3)`.
fn weighted_batch_net() -> PetriNet {
    let places = vec![Place::new(id("p_pack")), Place::new(id("p_raw"))];
    let transitions = vec![Transition::new(id("t_batch"))];
    let initial = BTreeMap::from([(id("p_pack"), 0), (id("p_raw"), 6)]);
    PetriNet::new(id("net-weighted-batch"), places, transitions, initial)
        .expect("create net")
        .with_pre_arc(id("p_raw"), id("t_batch"), 3)
        .expect("arc")
        .with_post_arc(id("p_pack"), id("t_batch"), 1)
        .expect("arc")
}

#[test]
fn incidence_matrix_equals_post_minus_pre() {
    let net = resource_pool_net();
    // Sorted places: p_busy, p_done, p_free, p_ready
    // Sorted transitions: t_acquire, t_release
    assert_eq!(
        net.pre_matrix().expect("pre"),
        vec![vec![0, 1], vec![0, 0], vec![1, 0], vec![1, 0]]
    );
    assert_eq!(
        net.post_matrix().expect("post"),
        vec![vec![1, 0], vec![0, 1], vec![0, 1], vec![0, 0]]
    );
    assert_eq!(
        net.incidence_matrix().expect("C"),
        vec![vec![1, -1], vec![0, 1], vec![-1, 1], vec![-1, 0]]
    );
}

#[test]
fn deterministic_firing_and_trace_replay_work() {
    let net = resource_pool_net();
    let m0 = net.initial_marking().expect("m0");
    assert_eq!(
        net.enabled_transitions(&m0).expect("enabled"),
        vec![id("t_acquire")]
    );
    assert!(net.fire(&m0, &id("t_release")).is_err());

    let trace = vec![
        id("t_acquire"),
        id("t_release"),
        id("t_acquire"),
        id("t_release"),
    ];
    let report = net.replay_from_initial(&trace).expect("replay");
    assert_eq!(report.steps.len(), 4);
    assert_eq!(
        report.final_marking,
        marking(&[("p_busy", 0), ("p_done", 2), ("p_free", 1), ("p_ready", 0)])
    );
    assert_eq!(report.firing_count[&id("t_acquire")], 2);
    assert_eq!(report.firing_count[&id("t_release")], 2);
}

#[test]
fn self_loop_respects_capacity_with_consume_before_produce() {
    let net = PetriNet::new(
        id("net-self-loop"),
        vec![Place::new(id("p1")).with_capacity(1)],
        vec![Transition::new(id("t_loop"))],
        BTreeMap::from([(id("p1"), 1)]),
    )
    .expect("net")
    .with_pre_arc(id("p1"), id("t_loop"), 1)
    .expect("pre")
    .with_post_arc(id("p1"), id("t_loop"), 1)
    .expect("post");

    let m0 = net.initial_marking().expect("m0");
    assert!(net.is_enabled(&m0, &id("t_loop")).expect("enabled"));
    assert_eq!(net.fire(&m0, &id("t_loop")).expect("fire"), m0);
    assert_eq!(net.incidence_entry(&id("p1"), &id("t_loop")), 0);
}

#[test]
fn p_invariants_exact_integer_and_rational_verification() {
    let net = weighted_batch_net();
    let rational_report =
        verify_p_invariant_rational(&net, &rat_weights(&[("p_raw", 1, 3), ("p_pack", 1, 1)]))
            .expect("verify rational p-inv");
    assert!(rational_report.holds);
    assert!(rational_report.semi_positive);
    assert_eq!(
        rational_report.normalized_weights,
        int_weights(&[("p_pack", 3), ("p_raw", 1)])
    );
    assert_eq!(rational_report.initial_weight, Some(6));

    let bad = verify_p_invariant(&net, &int_weights(&[("p_pack", 1), ("p_raw", 1)]))
        .expect("verify bad p-inv");
    assert!(!bad.holds);
    assert_eq!(bad.violating_ids, vec![id("t_batch")]);
    assert_eq!(bad.residuals[&id("t_batch")], -2);

    let zero = verify_p_invariant(&net, &int_weights(&[("p_pack", 0), ("p_raw", 0)]))
        .expect("verify zero p-inv");
    assert!(!zero.holds);
}

#[test]
fn p_invariant_basis_verifies_every_basis_vector() {
    let net = resource_pool_net();
    let basis = compute_p_invariant_basis(&net).expect("p-basis");
    assert_eq!(basis.len(), 2);
    for invariant in &basis {
        let report = verify_p_invariant(&net, &invariant.weights).expect("verify");
        assert!(report.holds);
    }
}

#[test]
fn t_invariant_verifies_cyclic_reproduction_and_basis() {
    let net = cyclic_net();
    let trace = vec![
        id("t_produce"),
        id("t_consume"),
        id("t_produce"),
        id("t_consume"),
    ];
    let repro = verify_t_invariant_reproduction(&net, &trace).expect("repro");
    assert!(repro.reproduces_initial);
    assert!(repro.verification.holds);
    assert_eq!(repro.parikh_vector[&id("t_produce")], 2);
    assert_eq!(repro.parikh_vector[&id("t_consume")], 2);

    let partial = verify_t_invariant_reproduction(&net, &[id("t_produce")]).expect("partial");
    assert!(!partial.reproduces_initial);
    assert!(!partial.verification.holds);

    let rat = verify_t_invariant_rational(
        &net,
        &rat_weights(&[("t_produce", 1, 2), ("t_consume", 1, 2)]),
    )
    .expect("rat t-inv");
    assert!(rat.holds);
    assert_eq!(
        rat.normalized_weights,
        int_weights(&[("t_consume", 1), ("t_produce", 1)])
    );

    let basis = compute_t_invariant_basis(&net).expect("t-basis");
    assert_eq!(basis.len(), 1);
    assert!(basis[0].semi_positive);
    assert!(
        verify_t_invariant(&net, &basis[0].weights)
            .expect("verify")
            .holds
    );
}

#[test]
fn invalid_inputs_fail_closed() {
    assert!(PetriNet::new(id("empty"), vec![], vec![], BTreeMap::new()).is_err());
    assert!(PetriNet::new(
        id("dup-place"),
        vec![Place::new(id("p")), Place::new(id("p"))],
        vec![],
        BTreeMap::new(),
    )
    .is_err());
    assert!(PetriNet::new(
        id("over-cap"),
        vec![Place::new(id("p")).with_capacity(1)],
        vec![],
        BTreeMap::from([(id("p"), 2)]),
    )
    .is_err());
    assert!(Rational::new(1, 0).is_err());

    let net = cyclic_net();
    assert!(verify_p_invariant(&net, &int_weights(&[("unknown", 1)])).is_err());
    assert!(verify_t_invariant(&net, &int_weights(&[("unknown", 1)])).is_err());
    assert!(net.with_pre_arc(id("missing"), id("t_produce"), 1).is_err());
}

#[test]
fn omega_marking_strict_dominance_treats_missing_as_zero() {
    let explicit_zero = OmegaMarking {
        tokens: BTreeMap::from([(id("p"), ExtendedToken::Finite(0))]),
    };
    let empty = OmegaMarking::default();
    let positive = OmegaMarking {
        tokens: BTreeMap::from([(id("p"), ExtendedToken::Finite(1))]),
    };

    assert!(explicit_zero.dominates(&empty));
    assert!(empty.dominates(&explicit_zero));
    assert!(!explicit_zero.strictly_dominates(&empty));
    assert!(!empty.strictly_dominates(&explicit_zero));
    assert!(positive.strictly_dominates(&empty));
    assert!(positive.strictly_dominates(&explicit_zero));
    assert!(!empty.strictly_dominates(&positive));
}

#[test]
fn model_and_invariant_types_roundtrip_serde() {
    let net = resource_pool_net();
    let encoded = serde_json::to_string(&net).expect("serialize net");
    let decoded: PetriNet = serde_json::from_str(&encoded).expect("deserialize net");
    assert_eq!(decoded, net);

    let report =
        verify_p_invariant(&net, &int_weights(&[("p_free", 1), ("p_busy", 1)])).expect("verify");
    let rep_json = serde_json::to_string(&report).expect("serialize report");
    let rep_back: InvariantVerificationReport =
        serde_json::from_str(&rep_json).expect("deserialize report");
    assert_eq!(rep_back, report);
}

proptest! {
    #[test]
    fn p_invariants_hold_across_arbitrary_valid_firing_sequences(steps in 0_usize..25, seed in any::<u64>()) {
        let net = resource_pool_net();
        let p_free_busy = int_weights(&[("p_free", 1), ("p_busy", 1)]);
        let p_work = int_weights(&[("p_ready", 1), ("p_busy", 1), ("p_done", 1)]);
        let mut current = net.initial_marking().expect("m0");
        let mut state = seed;
        for _ in 0..steps {
            let enabled = net.enabled_transitions(&current).expect("enabled");
            if enabled.is_empty() {
                break;
            }
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
            let idx = (state as usize) % enabled.len();
            current = net.fire(&current, &enabled[idx]).expect("fire");
            let c1 = check_marking_conservation(&net, &p_free_busy, &current).expect("c1");
            let c2 = check_marking_conservation(&net, &p_work, &current).expect("c2");
            prop_assert!(c1.conserved);
            prop_assert!(c2.conserved);
        }
    }
}
