use super::transport::{
    sinkhorn_transport, space_wasserstein_distance, SinkhornTransportReport, SpaceWassersteinInput,
    SpaceWassersteinReport,
};
use crate::space::{
    Cell, InMemorySpaceStore, Incidence, IncidenceOrientation, Space, SpaceWriter,
    TraversalDirection,
};
use higher_graphen_core::Id;
use std::collections::BTreeMap;

fn id(s: &str) -> Id {
    Id::new(s).expect("valid id")
}

fn line_store(n: usize) -> InMemorySpaceStore {
    let mut store = InMemorySpaceStore::new();
    let sp = id("space:line");
    store.create_space(Space::new(sp.clone(), "line")).unwrap();
    for i in 0..n {
        store
            .insert_cell(Cell::new(id(&format!("v{i}")), sp.clone(), 0, "node"))
            .unwrap();
    }
    for i in 0..(n.saturating_sub(1)) {
        store
            .insert_incidence(Incidence::new(
                id(&format!("e{i}")),
                sp.clone(),
                id(&format!("v{i}")),
                id(&format!("v{}", i + 1)),
                "edge",
                IncidenceOrientation::Undirected,
            ))
            .unwrap();
    }
    store
}

fn dist(pairs: &[(&str, f64)]) -> BTreeMap<Id, f64> {
    pairs.iter().map(|&(k, v)| (id(k), v)).collect()
}

fn assert_marginals(report: &SinkhornTransportReport, expected_a: &[f64], expected_b: &[f64]) {
    for (i, &target) in expected_a.iter().enumerate() {
        let row_sum: f64 = report.coupling[i].iter().sum();
        assert!(
            (row_sum - target).abs() < 1e-6,
            "row {i}: {row_sum} vs {target}"
        );
    }
    for (j, &target) in expected_b.iter().enumerate() {
        let col_sum: f64 = report.coupling.iter().map(|row| row[j]).sum();
        assert!(
            (col_sum - target).abs() < 1e-6,
            "col {j}: {col_sum} vs {target}"
        );
    }
}

#[test]
fn sinkhorn_identity_distance_is_near_zero_and_conserves_marginals() {
    let a = [0.25, 0.5, 0.25];
    let cost = vec![
        vec![0.0, 1.0, 2.0],
        vec![1.0, 0.0, 1.0],
        vec![2.0, 1.0, 0.0],
    ];
    let rep = sinkhorn_transport(&a, &a, &cost, 0.05, 500, 1e-7).unwrap();
    assert!(
        rep.converged,
        "err={}, iters={}, cost={}",
        rep.marginal_error, rep.iterations, rep.transport_cost
    );
    assert!(rep.marginal_error <= 1e-7);
    assert!(rep.transport_cost < 1e-6, "cost = {}", rep.transport_cost);
    assert_marginals(&rep, &a, &a);
}

#[test]
fn sinkhorn_handles_symmetry_and_zero_mass_entries() {
    let a = [0.0, 0.4, 0.6];
    let b = [0.5, 0.0, 0.5];
    let cost = vec![
        vec![0.0, 1.0, 2.0],
        vec![1.0, 0.0, 1.0],
        vec![2.0, 1.0, 0.0],
    ];
    let ab = sinkhorn_transport(&a, &b, &cost, 0.05, 500, 1e-9).unwrap();
    let ba = sinkhorn_transport(&b, &a, &cost, 0.05, 500, 1e-9).unwrap();
    assert!(
        ab.converged && ba.converged,
        "ab=({}, {}), ba=({}, {})",
        ab.marginal_error,
        ab.iterations,
        ba.marginal_error,
        ba.iterations
    );
    assert!((ab.transport_cost - ba.transport_cost).abs() < 1e-6);
    assert_marginals(&ab, &a, &b);
    assert_eq!(ab.coupling[0], vec![0.0, 0.0, 0.0]);
    assert_eq!(ab.dual_u[0], 0.0);
    assert_eq!(ab.dual_v[1], 0.0);
    assert!(ab.dual_u.iter().all(|v| v.is_finite()));
    assert!(ab.dual_v.iter().all(|v| v.is_finite()));
}

#[test]
fn sinkhorn_stabilizes_extreme_small_epsilon_without_nan() {
    let a = [0.5, 0.5];
    let b = [0.2, 0.8];
    let cost = vec![vec![0.0, 10.0], vec![10.0, 0.0]];
    // cost / epsilon = 1000 underflows exp(-1000) in f64; verify no NaN/Inf and
    // confirm mass stays on the diagonal (non-zero marginal error, near-zero cost).
    let extreme = sinkhorn_transport(&a, &b, &cost, 0.01, 500, 1e-8).unwrap();
    let row_err: f64 = extreme
        .coupling
        .iter()
        .zip(a.iter())
        .map(|(row, &target)| (row.iter().sum::<f64>() - target).abs())
        .sum();
    let col_err: f64 = (0..b.len())
        .map(|j| (extreme.coupling.iter().map(|row| row[j]).sum::<f64>() - b[j]).abs())
        .sum();
    assert!((extreme.marginal_error - (row_err + col_err)).abs() < 1e-12);
    assert!(!extreme.converged);
    assert!(extreme.marginal_error > 0.5);
    assert!(extreme.transport_cost.is_finite() && extreme.transport_cost < 1e-6);
    assert!(extreme.dual_u.iter().all(|v| v.is_finite()));
    assert!(extreme.dual_v.iter().all(|v| v.is_finite()));
    assert!(extreme
        .coupling
        .iter()
        .flatten()
        .all(|v| v.is_finite() && *v >= 0.0));

    // Well-conditioned regime (cost / epsilon = 20) converges to exact cost 3.0.
    let rep = sinkhorn_transport(&a, &b, &cost, 0.5, 500, 1e-8).unwrap();
    assert!(rep.converged);
    assert!(
        (rep.transport_cost - 3.0).abs() < 1e-4,
        "got {}",
        rep.transport_cost
    );
    assert_marginals(&rep, &a, &b);
}

#[test]
fn space_wasserstein_approximates_line_metric_within_entropic_tolerance() {
    let store = line_store(5);
    let sp = id("space:line");
    let mu = dist(&[("v0", 0.5), ("v1", 0.5)]);
    let nu = dist(&[("v2", 0.5), ("v3", 0.5)]);
    let xi = dist(&[("v4", 1.0)]);

    let d_mm = space_wasserstein_distance(
        &store,
        &SpaceWassersteinInput::new(sp.clone(), mu.clone(), mu.clone()),
    )
    .unwrap();
    let d_mn = space_wasserstein_distance(
        &store,
        &SpaceWassersteinInput::new(sp.clone(), mu.clone(), nu.clone()),
    )
    .unwrap();
    let d_nm = space_wasserstein_distance(
        &store,
        &SpaceWassersteinInput::new(sp.clone(), nu.clone(), mu.clone()),
    )
    .unwrap();
    let d_nx = space_wasserstein_distance(
        &store,
        &SpaceWassersteinInput::new(sp.clone(), nu, xi.clone()),
    )
    .unwrap();
    let d_mx = space_wasserstein_distance(&store, &SpaceWassersteinInput::new(sp, mu, xi)).unwrap();

    assert!(d_mm.distance < 1e-6);
    assert!((d_mn.distance - 2.0).abs() < 1e-4, "got {}", d_mn.distance);
    assert!((d_mn.distance - d_nm.distance).abs() < 1e-6);
    assert!(d_mx.distance <= d_mn.distance + d_nx.distance + 1e-5);
}

#[test]
fn transport_rejects_invalid_inputs_and_disconnected_space() {
    let cost = vec![vec![0.0, 1.0], vec![1.0, 0.0]];
    assert!(sinkhorn_transport(&[], &[1.0], &cost, 0.1, 10, 1e-6).is_err());
    assert!(sinkhorn_transport(&[-0.1, 1.1], &[0.5, 0.5], &cost, 0.1, 10, 1e-6).is_err());
    assert!(sinkhorn_transport(&[f64::NAN, 1.0], &[0.5, 0.5], &cost, 0.1, 10, 1e-6).is_err());
    assert!(sinkhorn_transport(&[0.0, 0.0], &[0.5, 0.5], &cost, 0.1, 10, 1e-6).is_err());
    assert!(sinkhorn_transport(&[0.5, 0.5], &[0.5, 0.5], &cost, 0.0, 10, 1e-6).is_err());
    assert!(sinkhorn_transport(&[0.5, 0.5], &[0.5, 0.5], &cost, f64::INFINITY, 10, 1e-6).is_err());
    assert!(sinkhorn_transport(
        &[0.5, 0.5],
        &[0.5, 0.5],
        &[vec![0.0, -1.0], vec![1.0, 0.0]],
        0.1,
        10,
        1e-6
    )
    .is_err());
    assert!(sinkhorn_transport(&[0.5, 0.5], &[0.5, 0.5], &[vec![0.0]], 0.1, 10, 1e-6).is_err());

    let mut store = line_store(2);
    store
        .insert_cell(Cell::new(id("isolated"), id("space:line"), 0, "node"))
        .unwrap();
    let req = SpaceWassersteinInput::new(
        id("space:line"),
        dist(&[("v0", 1.0)]),
        dist(&[("isolated", 1.0)]),
    )
    .in_direction(TraversalDirection::Both);
    assert!(space_wasserstein_distance(&store, &req).is_err());
}

#[test]
fn transport_types_roundtrip_serde_json_and_deny_unknown_fields() {
    let store = line_store(3);
    let input = SpaceWassersteinInput::new(
        id("space:line"),
        dist(&[("v0", 0.5), ("v1", 0.5)]),
        dist(&[("v1", 0.5), ("v2", 0.5)]),
    );
    let encoded_in = serde_json::to_string(&input).unwrap();
    let decoded_in: SpaceWassersteinInput = serde_json::from_str(&encoded_in).unwrap();
    assert_eq!(input, decoded_in);

    let report = space_wasserstein_distance(&store, &input).unwrap();
    let encoded_rep = serde_json::to_string(&report).unwrap();
    let decoded_rep: SpaceWassersteinReport = serde_json::from_str(&encoded_rep).unwrap();
    assert_eq!(report.space_id, decoded_rep.space_id);
    assert_eq!(report.source_cells, decoded_rep.source_cells);
    assert_eq!(report.target_cells, decoded_rep.target_cells);
    assert_eq!(report.cost_matrix, decoded_rep.cost_matrix);
    assert_eq!(
        report.transport.iterations,
        decoded_rep.transport.iterations
    );
    assert_eq!(report.transport.converged, decoded_rep.transport.converged);
    assert!((report.distance - decoded_rep.distance).abs() < 1e-12);
    assert!((report.transport.marginal_error - decoded_rep.transport.marginal_error).abs() < 1e-12);

    let mut bad: serde_json::Value = serde_json::from_str(&encoded_rep).unwrap();
    bad["extra"] = serde_json::json!(1);
    assert!(serde_json::from_value::<SpaceWassersteinReport>(bad).is_err());
}

#[test]
fn sinkhorn_dual_potentials_reconstruct_coupling_and_reject_overflow() {
    let a = [0.3, 0.7];
    let b = [0.6, 0.4];
    let cost = vec![vec![0.5, 2.0], vec![1.5, 0.2]];
    let eps = 0.2;
    let rep = sinkhorn_transport(&a, &b, &cost, eps, 500, 1e-10).unwrap();
    assert!(
        rep.converged,
        "err={}, iters={}, cost={}",
        rep.marginal_error, rep.iterations, rep.transport_cost
    );
    for (i, row) in rep.coupling.iter().enumerate() {
        for (j, &p) in row.iter().enumerate() {
            let expected = ((rep.dual_u[i] + rep.dual_v[j] - cost[i][j]) / eps).exp();
            assert!((p - expected).abs() < 1e-12, "({i},{j}): {p} vs {expected}");
        }
    }
    let huge_cost = vec![vec![0.0, f64::MAX], vec![f64::MAX, 0.0]];
    assert!(sinkhorn_transport(&a, &b, &huge_cost, 1e-10, 10, 1e-6).is_err());
    assert!(sinkhorn_transport(&a, &b, &cost, eps, 0, 1e-6).is_err());
    assert!(sinkhorn_transport(&a, &b, &cost, eps, 10, -1e-6).is_err());
    assert!(sinkhorn_transport(&a, &b, &cost, eps, 10, f64::NAN).is_err());
}

#[test]
fn space_wasserstein_uses_weighted_shortest_paths_and_rejects_bad_weights() {
    let mut store = InMemorySpaceStore::new();
    let sp = id("space:w");
    store.create_space(Space::new(sp.clone(), "w")).unwrap();
    for v in ["a", "b", "c"] {
        store
            .insert_cell(Cell::new(id(v), sp.clone(), 0, "node"))
            .unwrap();
    }
    for (eid, u, v, w) in [
        ("e1", "a", "b", 1.5),
        ("e2", "b", "c", 2.0),
        ("e3", "a", "c", 10.0),
    ] {
        store
            .insert_incidence(
                Incidence::new(
                    id(eid),
                    sp.clone(),
                    id(u),
                    id(v),
                    "road",
                    IncidenceOrientation::Undirected,
                )
                .with_weight(w),
            )
            .unwrap();
    }
    let req = SpaceWassersteinInput::new(sp.clone(), dist(&[("a", 1.0)]), dist(&[("c", 1.0)]));
    let rep = space_wasserstein_distance(&store, &req).unwrap();
    assert!((rep.distance - 3.5).abs() < 1e-6, "got {}", rep.distance);

    let missing_space =
        SpaceWassersteinInput::new(id("space:none"), dist(&[("a", 1.0)]), dist(&[("c", 1.0)]));
    assert!(space_wasserstein_distance(&store, &missing_space).is_err());

    let neg_w = SpaceWassersteinInput::new(sp.clone(), dist(&[("a", -1.0)]), dist(&[("c", 1.0)]));
    assert!(space_wasserstein_distance(&store, &neg_w).is_err());
    let nan_w =
        SpaceWassersteinInput::new(sp.clone(), dist(&[("a", f64::NAN)]), dist(&[("c", 1.0)]));
    assert!(space_wasserstein_distance(&store, &nan_w).is_err());

    store
        .insert_incidence(
            Incidence::new(
                id("e_neg"),
                sp.clone(),
                id("a"),
                id("b"),
                "bad",
                IncidenceOrientation::Undirected,
            )
            .with_weight(-2.0),
        )
        .unwrap();
    let bad_edge = SpaceWassersteinInput::new(sp, dist(&[("a", 1.0)]), dist(&[("b", 1.0)]));
    assert!(space_wasserstein_distance(&store, &bad_edge).is_err());
}

#[test]
fn sinkhorn_handles_h7_numeric_extremes_and_reports_entropic_self_bias() {
    // H7 trigger 1: at 1e308 with eps=1.0, IEEE-754 loses ln(2) ULP precision and
    // must fail closed with a numeric-range error rather than returning NaN/Inf.
    let big = sinkhorn_transport(
        &[0.5, 0.5],
        &[1.0],
        &[vec![1e308], vec![1e308]],
        1.0,
        50,
        1e-9,
    );
    assert!(big.is_err());

    // H7 trigger 2: epsilon = f64::MAX overflows physical dual potentials to -inf.
    let inf_dual = sinkhorn_transport(
        &[0.5, 0.5],
        &[0.5, 0.5],
        &[vec![0.0, 0.0], vec![0.0, 0.0]],
        f64::MAX,
        50,
        1e-9,
    );
    assert!(inf_dual.is_err());

    // M3: exact entropic self-transport bias d / (1 + exp(d / eps)) on 2-point uniform space.
    let d = 0.05;
    let eps = 0.05;
    let bias_rep = sinkhorn_transport(
        &[0.5, 0.5],
        &[0.5, 0.5],
        &[vec![0.0, d], vec![d, 0.0]],
        eps,
        200,
        1e-12,
    )
    .unwrap();
    let expected_bias = d / (1.0 + (d / eps).exp());
    assert!((bias_rep.transport_cost - expected_bias).abs() < 1e-12);
}

#[test]
fn space_wasserstein_respects_direction_and_relation_filters() {
    let mut store = InMemorySpaceStore::new();
    let sp = id("space:dir");
    store.create_space(Space::new(sp.clone(), "dir")).unwrap();
    for v in ["a", "b"] {
        store
            .insert_cell(Cell::new(id(v), sp.clone(), 0, "node"))
            .unwrap();
    }
    store
        .insert_incidence(
            Incidence::new(
                id("e_call"),
                sp.clone(),
                id("a"),
                id("b"),
                "calls",
                IncidenceOrientation::Directed,
            )
            .with_weight(2.5),
        )
        .unwrap();
    let fwd = SpaceWassersteinInput::new(sp.clone(), dist(&[("a", 1.0)]), dist(&[("b", 1.0)]))
        .in_direction(TraversalDirection::Outgoing)
        .with_relation_types(["calls".to_owned()]);
    let rep = space_wasserstein_distance(&store, &fwd).unwrap();
    assert!((rep.distance - 2.5).abs() < 1e-6);

    let rev = SpaceWassersteinInput::new(sp.clone(), dist(&[("b", 1.0)]), dist(&[("a", 1.0)]))
        .in_direction(TraversalDirection::Outgoing)
        .with_relation_types(["calls".to_owned()]);
    assert!(space_wasserstein_distance(&store, &rev).is_err());

    let filtered = SpaceWassersteinInput::new(sp.clone(), dist(&[("a", 1.0)]), dist(&[("b", 1.0)]))
        .in_direction(TraversalDirection::Outgoing)
        .with_relation_types(["other".to_owned()]);
    assert!(space_wasserstein_distance(&store, &filtered).is_err());

    // F19: incoming traversal follows reverse orientation and satisfies marginals independently.
    let inc_ok = SpaceWassersteinInput::new(sp.clone(), dist(&[("b", 1.0)]), dist(&[("a", 1.0)]))
        .in_direction(TraversalDirection::Incoming)
        .with_relation_types(["calls".to_owned()]);
    let inc_rep = space_wasserstein_distance(&store, &inc_ok).unwrap();
    assert!((inc_rep.distance - 2.5).abs() < 1e-6);
    assert_marginals(&inc_rep.transport, &[1.0], &[1.0]);

    let inc_fail = SpaceWassersteinInput::new(sp, dist(&[("a", 1.0)]), dist(&[("b", 1.0)]))
        .in_direction(TraversalDirection::Incoming)
        .with_relation_types(["calls".to_owned()]);
    assert!(space_wasserstein_distance(&store, &inc_fail).is_err());
}

#[test]
fn transport_rejects_weight_underflow_and_dijkstra_overflow() {
    // F17: extreme dynamic range must fail closed instead of silently dropping positive support.
    let cost = vec![vec![0.0, 1.0], vec![1.0, 0.0]];
    assert!(sinkhorn_transport(&[1e-200, 1e200], &[0.5, 0.5], &cost, 0.5, 50, 1e-6).is_err());

    // F18: overflowing shortest-path sum must report numeric_range, not "unreachable".
    let mut store = InMemorySpaceStore::new();
    let sp = id("space:ovf");
    store.create_space(Space::new(sp.clone(), "ovf")).unwrap();
    for v in ["a", "b", "c"] {
        store
            .insert_cell(Cell::new(id(v), sp.clone(), 0, "node"))
            .unwrap();
    }
    for (eid, u, v) in [("e1", "a", "b"), ("e2", "b", "c")] {
        store
            .insert_incidence(
                Incidence::new(
                    id(eid),
                    sp.clone(),
                    id(u),
                    id(v),
                    "huge",
                    IncidenceOrientation::Undirected,
                )
                .with_weight(1e308),
            )
            .unwrap();
    }
    let req = SpaceWassersteinInput::new(sp, dist(&[("a", 1.0)]), dist(&[("c", 1.0)]));
    let err = space_wasserstein_distance(&store, &req).unwrap_err();
    assert!(
        err.to_string().contains("numeric_range") || err.to_string().contains("overflow"),
        "unexpected error: {err}"
    );

    // G7: 2-vertex undirected edge weight 1e308 must succeed (reverse walk b -> a skipped).
    let mut pair_store = InMemorySpaceStore::new();
    let psp = id("space:pair");
    pair_store
        .create_space(Space::new(psp.clone(), "pair"))
        .unwrap();
    for v in ["a", "b"] {
        pair_store
            .insert_cell(Cell::new(id(v), psp.clone(), 0, "node"))
            .unwrap();
    }
    pair_store
        .insert_incidence(
            Incidence::new(
                id("ab"),
                psp.clone(),
                id("a"),
                id("b"),
                "huge",
                IncidenceOrientation::Undirected,
            )
            .with_weight(1e308),
        )
        .unwrap();
    let pair_req = SpaceWassersteinInput::new(psp, dist(&[("a", 1.0)]), dist(&[("b", 1.0)]))
        .with_sinkhorn_params(1.0, 50, 1e-6);
    let pair_rep = space_wasserstein_distance(&pair_store, &pair_req).unwrap();
    assert_eq!(pair_rep.distance, 1e308);
}
