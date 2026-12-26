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
/// `p_free` (1) + `p_ready` (2) -> `t_acquire` -> `p_busy` (0);
/// `p_busy` -> `t_release` -> `p_free` + `p_done`.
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

/// Branching resource net where multiple transitions are concurrently enabled.
fn branching_resource_net() -> PetriNet {
    let places = vec![
        Place::new(id("p_busy_a")),
        Place::new(id("p_busy_b")),
        Place::new(id("p_done")),
        Place::new(id("p_free")),
        Place::new(id("p_ready")),
    ];
    let transitions = vec![
        Transition::new(id("t_acq_a")),
        Transition::new(id("t_acq_b")),
        Transition::new(id("t_rel_a")),
        Transition::new(id("t_rel_b")),
    ];
    let initial = BTreeMap::from([
        (id("p_free"), 2),
        (id("p_ready"), 4),
        (id("p_busy_a"), 0),
        (id("p_busy_b"), 0),
        (id("p_done"), 0),
    ]);
    PetriNet::new(id("net-branching-pool"), places, transitions, initial)
        .expect("net")
        .with_pre_arc(id("p_free"), id("t_acq_a"), 1)
        .expect("arc")
        .with_pre_arc(id("p_ready"), id("t_acq_a"), 1)
        .expect("arc")
        .with_post_arc(id("p_busy_a"), id("t_acq_a"), 1)
        .expect("arc")
        .with_pre_arc(id("p_free"), id("t_acq_b"), 1)
        .expect("arc")
        .with_pre_arc(id("p_ready"), id("t_acq_b"), 1)
        .expect("arc")
        .with_post_arc(id("p_busy_b"), id("t_acq_b"), 1)
        .expect("arc")
        .with_pre_arc(id("p_busy_a"), id("t_rel_a"), 1)
        .expect("arc")
        .with_post_arc(id("p_free"), id("t_rel_a"), 1)
        .expect("arc")
        .with_post_arc(id("p_done"), id("t_rel_a"), 1)
        .expect("arc")
        .with_pre_arc(id("p_busy_b"), id("t_rel_b"), 1)
        .expect("arc")
        .with_post_arc(id("p_free"), id("t_rel_b"), 1)
        .expect("arc")
        .with_post_arc(id("p_done"), id("t_rel_b"), 1)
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

/// Weighted batch net: `t_batch` takes 3 tokens of `p_raw` to make 1 token of `p_pack`.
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

fn spans_over_z_2d(b0: [i128; 3], b1: [i128; 3], target: [i128; 3]) -> bool {
    // Solve c0 * b0 + c1 * b1 == target over Z using 2x2 determinant on first two coords.
    let det = b0[0] * b1[1] - b1[0] * b0[1];
    let num0 = target[0] * b1[1] - b1[0] * target[1];
    let num1 = b0[0] * target[1] - target[0] * b0[1];
    if det == 0 || num0 % det != 0 || num1 % det != 0 {
        return false;
    }
    let c0 = num0 / det;
    let c1 = num1 / det;
    c0 * b0[2] + c1 * b1[2] == target[2]
}

#[test]
fn incidence_matrix_equals_post_minus_pre() {
    let net = resource_pool_net();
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
fn token_overflow_errors_instead_of_disabling_transition() {
    let uncap = PetriNet::new(
        id("net-overflow-uncap"),
        vec![Place::new(id("p"))],
        vec![Transition::new(id("t_inc"))],
        BTreeMap::from([(id("p"), u64::MAX)]),
    )
    .expect("net")
    .with_post_arc(id("p"), id("t_inc"), 1)
    .expect("arc");
    let m0 = uncap.initial_marking().expect("m0");
    assert!(uncap.is_enabled(&m0, &id("t_inc")).is_err());
    assert!(uncap.enabled_transitions(&m0).is_err());
    assert!(uncap.fire(&m0, &id("t_inc")).is_err());

    let capped = PetriNet::new(
        id("net-overflow-cap"),
        vec![Place::new(id("p")).with_capacity(u64::MAX)],
        vec![Transition::new(id("t_inc"))],
        BTreeMap::from([(id("p"), u64::MAX)]),
    )
    .expect("net")
    .with_post_arc(id("p"), id("t_inc"), 1)
    .expect("arc");
    let cm0 = capped.initial_marking().expect("m0");
    assert!(!capped
        .is_enabled(&cm0, &id("t_inc"))
        .expect("cap blocks cleanly"));
    assert!(capped
        .enabled_transitions(&cm0)
        .expect("no error")
        .is_empty());

    // F7: bounded capacity block must win over uncapacitated overflow regardless of place order.
    for uncap_name in ["a_uncap", "z_uncap"] {
        let mixed = PetriNet::new(
            id("net-order-indep"),
            vec![
                Place::new(id(uncap_name)),
                Place::new(id("m_cap")).with_capacity(1),
            ],
            vec![Transition::new(id("t_both"))],
            BTreeMap::from([(id(uncap_name), u64::MAX), (id("m_cap"), 1)]),
        )
        .expect("net")
        .with_post_arc(id(uncap_name), id("t_both"), 1)
        .expect("arc")
        .with_post_arc(id("m_cap"), id("t_both"), 1)
        .expect("arc");
        let mm0 = mixed.initial_marking().expect("m0");
        assert!(!mixed
            .is_enabled(&mm0, &id("t_both"))
            .expect("capacity blocks before overflow"));
        assert!(!mixed
            .is_enabled_omega(&mm0.to_omega(), &id("t_both"))
            .expect("omega enabling matches concrete"));
    }
}

#[test]
fn p_invariants_keep_submitted_orientation_consistently() {
    let net = cyclic_net();
    let neg_int = verify_p_invariant(&net, &int_weights(&[("p_buf", -2), ("p_idle", -2)]))
        .expect("verify negative int");
    let neg_rat =
        verify_p_invariant_rational(&net, &rat_weights(&[("p_buf", -2, 1), ("p_idle", -2, 1)]))
            .expect("verify negative rat");
    assert!(neg_int.holds);
    assert!(!neg_int.semi_positive);
    assert_eq!(neg_int.scale_factor, -2);
    assert_eq!(neg_int.initial_weight, Some(-2));
    assert_eq!(
        neg_int.original_weights,
        int_weights(&[("p_buf", -2), ("p_idle", -2)])
    );
    assert_eq!(
        neg_int.normalized_weights,
        int_weights(&[("p_buf", 1), ("p_idle", 1)])
    );
    // F8: integer [-2, -2] and rational [-2/1, -2/1] must yield identical reports.
    assert_eq!(neg_rat, neg_int);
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
fn invariant_basis_generates_saturated_integer_kernel_over_z() {
    // Incidence matrix C = [2, 1, 1] -> (1, -1, -1) MUST be in the Z-span of the T-basis.
    let t_net = PetriNet::new(
        id("net-z-kernel-t"),
        vec![Place::new(id("p0"))],
        vec![
            Transition::new(id("t0")),
            Transition::new(id("t1")),
            Transition::new(id("t2")),
        ],
        BTreeMap::from([(id("p0"), 0)]),
    )
    .expect("net")
    .with_post_arc(id("p0"), id("t0"), 2)
    .expect("arc")
    .with_post_arc(id("p0"), id("t1"), 1)
    .expect("arc")
    .with_post_arc(id("p0"), id("t2"), 1)
    .expect("arc");

    let t_basis = compute_t_invariant_basis(&t_net).expect("t-basis");
    assert_eq!(t_basis.len(), 2);
    let b0 = [
        t_basis[0].weights[&id("t0")],
        t_basis[0].weights[&id("t1")],
        t_basis[0].weights[&id("t2")],
    ];
    let b1 = [
        t_basis[1].weights[&id("t0")],
        t_basis[1].weights[&id("t1")],
        t_basis[1].weights[&id("t2")],
    ];
    assert!(spans_over_z_2d(b0, b1, [1, -1, -1]));

    // Transpose C^T = [[2], [1], [1]] -> (1, -1, -1) MUST be in the Z-span of the P-basis.
    let p_net = PetriNet::new(
        id("net-z-kernel-p"),
        vec![
            Place::new(id("p0")),
            Place::new(id("p1")),
            Place::new(id("p2")),
        ],
        vec![Transition::new(id("t0"))],
        BTreeMap::new(),
    )
    .expect("net")
    .with_post_arc(id("p0"), id("t0"), 2)
    .expect("arc")
    .with_post_arc(id("p1"), id("t0"), 1)
    .expect("arc")
    .with_post_arc(id("p2"), id("t0"), 1)
    .expect("arc");

    let p_basis = compute_p_invariant_basis(&p_net).expect("p-basis");
    assert_eq!(p_basis.len(), 2);
    let p0 = [
        p_basis[0].weights[&id("p0")],
        p_basis[0].weights[&id("p1")],
        p_basis[0].weights[&id("p2")],
    ];
    let p1 = [
        p_basis[1].weights[&id("p0")],
        p_basis[1].weights[&id("p1")],
        p_basis[1].weights[&id("p2")],
    ];
    assert!(spans_over_z_2d(p0, p1, [1, -1, -1]));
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
fn invalid_inputs_and_conservation_validation_fail_closed() {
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

    let capped = PetriNet::new(
        id("net-cap-check"),
        vec![Place::new(id("p")).with_capacity(1), Place::new(id("q"))],
        vec![],
        BTreeMap::from([(id("p"), 1)]),
    )
    .expect("net");
    let weights = int_weights(&[("p", 1), ("q", 1)]);
    assert!(check_marking_conservation(&capped, &weights, &marking(&[("p", 1)])).is_ok());
    assert!(check_marking_conservation(&capped, &weights, &marking(&[("p", 2)])).is_err());
    assert!(check_marking_conservation(&capped, &weights, &marking(&[("unknown", 1)])).is_err());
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
fn model_and_extended_token_serde_reject_unknown_fields() {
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
    let bad_rep = rep_json.replacen('{', r#"{"unexpected":true,"#, 1);
    assert!(serde_json::from_str::<InvariantVerificationReport>(&bad_rep).is_err());

    let bad_tok = r#"{"kind":"finite","value":3,"unexpected":true}"#;
    assert!(serde_json::from_str::<ExtendedToken>(bad_tok).is_err());
    let bad_omega = r#"{"tokens":{"p":{"kind":"finite","value":3,"unexpected":true}}}"#;
    assert!(serde_json::from_str::<OmegaMarking>(bad_omega).is_err());
}

proptest! {
    #[test]
    fn p_invariants_hold_across_branching_firing_sequences(steps in 0_usize..25, seed in any::<u64>()) {
        let net = branching_resource_net();
        let p_pool = int_weights(&[("p_free", 1), ("p_busy_a", 1), ("p_busy_b", 1)]);
        let p_work = int_weights(&[("p_ready", 1), ("p_busy_a", 1), ("p_busy_b", 1), ("p_done", 1)]);
        let mut current = net.initial_marking().expect("m0");
        let mut state = seed;
        let mut saw_branch = false;
        for _ in 0..steps {
            let enabled = net.enabled_transitions(&current).expect("enabled");
            if enabled.is_empty() {
                break;
            }
            if enabled.len() > 1 {
                saw_branch = true;
            }
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
            let idx = (state as usize) % enabled.len();
            current = net.fire(&current, &enabled[idx]).expect("fire");
            let c1 = check_marking_conservation(&net, &p_pool, &current).expect("c1");
            let c2 = check_marking_conservation(&net, &p_work, &current).expect("c2");
            prop_assert!(c1.conserved);
            prop_assert!(c2.conserved);
        }
        if steps > 0 {
            prop_assert!(saw_branch);
        }
    }
}
