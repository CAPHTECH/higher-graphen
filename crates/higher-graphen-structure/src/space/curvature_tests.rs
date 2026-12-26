use super::curvature::{
    forman_ricci_curvature, ollivier_ricci_curvature, FormanRicciInput, FormanRicciReport,
    OllivierRicciInput, OllivierRicciReport,
};
use crate::space::{
    Cell, InMemorySpaceStore, Incidence, IncidenceOrientation, OrientedEdge, OrientedFace, Space,
    SpaceWriter,
};
use higher_graphen_core::Id;

fn id(s: &str) -> Id {
    Id::new(s).expect("valid id")
}

fn edge(name: &str, from: usize, to: usize) -> OrientedEdge {
    OrientedEdge {
        edge_id: id(name),
        from_idx: from,
        to_idx: to,
    }
}

fn build_space(nodes: &[&str], edges: &[(&str, &str, &str, Option<f64>)]) -> InMemorySpaceStore {
    let mut store = InMemorySpaceStore::new();
    let sp = id("space:g");
    store.create_space(Space::new(sp.clone(), "g")).unwrap();
    for &n in nodes {
        store
            .insert_cell(Cell::new(id(n), sp.clone(), 0, "node"))
            .unwrap();
    }
    for &(eid, u, v, w) in edges {
        let mut inc = Incidence::new(
            id(eid),
            sp.clone(),
            id(u),
            id(v),
            "link",
            IncidenceOrientation::Undirected,
        );
        if let Some(weight) = w {
            inc = inc.with_weight(weight);
        }
        store.insert_incidence(inc).unwrap();
    }
    store
}

fn build_barbell_complex() -> FormanRicciInput {
    let cells = vec![id("v0"), id("v1"), id("v2"), id("v3"), id("v4"), id("v5")];
    let edges = vec![
        edge("e01", 0, 1),
        edge("e12", 1, 2),
        edge("e20", 2, 0),
        edge("e23_bridge", 2, 3),
        edge("e34", 3, 4),
        edge("e45", 4, 5),
        edge("e53", 5, 3),
    ];
    let faces = vec![
        OrientedFace {
            face_id: id("f_left"),
            boundary_edges: vec![(0, 1), (1, 1), (2, 1)],
        },
        OrientedFace {
            face_id: id("f_right"),
            boundary_edges: vec![(4, 1), (5, 1), (6, 1)],
        },
    ];
    FormanRicciInput::new(cells, edges, faces)
}

#[test]
fn forman_clique_positive_and_bridge_negative_with_sorted_witnesses() {
    let rep = forman_ricci_curvature(&build_barbell_complex()).unwrap();
    assert_eq!(rep.edge_curvatures[&id("e23_bridge")], -2.0);
    assert_eq!(rep.edge_curvatures[&id("e01")], 3.0);
    assert_eq!(rep.edge_curvatures[&id("e12")], 2.0);
    assert_eq!(rep.negative_bottlenecks.len(), 1);
    assert_eq!(rep.negative_bottlenecks[0].edge_id, id("e23_bridge"));
    assert_eq!(rep.positive_cores[0].edge_id, id("e01"));
    assert_eq!(rep.positive_cores[1].edge_id, id("e45"));
}

#[test]
fn forman_weighted_graph_and_tree_match_analytical_values() {
    let cells = vec![id("r"), id("a"), id("b"), id("c")];
    let edges = vec![edge("ra", 0, 1), edge("rb", 0, 2), edge("rc", 0, 3)];
    let star = FormanRicciInput::new(cells.clone(), edges.clone(), vec![]);
    let rep_unw = forman_ricci_curvature(&star).unwrap();
    assert!((rep_unw.edge_curvatures[&id("ra")] - 0.0).abs() < 1e-12);

    let weighted = star.with_weights(vec![2.0, 1.0, 1.0, 1.0], vec![1.0, 1.0, 1.0], vec![]);
    let rep_w = forman_ricci_curvature(&weighted).unwrap();
    // F(ra) = 1 * ((2 + 1) - 2 * 2) = -1.0
    assert!((rep_w.edge_curvatures[&id("ra")] - (-1.0)).abs() < 1e-12);
    assert!(rep_w.mean_curvature < 0.0);
}

#[test]
fn ollivier_positive_on_clique_and_negative_on_barbell_bridge() {
    let k4_edges = [
        ("e01", "v0", "v1", None),
        ("e02", "v0", "v2", None),
        ("e03", "v0", "v3", None),
        ("e12", "v1", "v2", None),
        ("e13", "v1", "v3", None),
        ("e23", "v2", "v3", None),
    ];
    let k4 = build_space(&["v0", "v1", "v2", "v3"], &k4_edges);
    let k4_rep =
        ollivier_ricci_curvature(&k4, &OllivierRicciInput::new(id("space:g")).with_alpha(0.0))
            .unwrap();
    assert!(
        k4_rep.all_converged,
        "max_err={}",
        k4_rep.max_marginal_error
    );
    for &k in k4_rep.edge_curvatures.values() {
        assert!((k - (2.0 / 3.0)).abs() < 1e-2, "got {k}");
    }

    let barbell_edges = [
        ("e01", "v0", "v1", None),
        ("e12", "v1", "v2", None),
        ("e20", "v2", "v0", None),
        ("bridge", "v2", "v3", None),
        ("e34", "v3", "v4", None),
        ("e45", "v4", "v5", None),
        ("e53", "v5", "v3", None),
    ];
    let barbell = build_space(&["v0", "v1", "v2", "v3", "v4", "v5"], &barbell_edges);
    let rep = ollivier_ricci_curvature(
        &barbell,
        &OllivierRicciInput::new(id("space:g")).with_alpha(0.5),
    )
    .unwrap();
    assert!(rep.all_converged);
    let bridge_k = rep.edge_curvatures[&id("bridge")];
    assert!(
        (bridge_k - (-1.0 / 3.0)).abs() < 1e-3,
        "bridge_k = {bridge_k}"
    );
    assert_eq!(rep.negative_bottlenecks[0].edge_id, id("bridge"));
    assert!(rep.edge_curvatures[&id("e01")] > 0.5);
}

#[test]
fn curvature_rejects_invalid_inputs() {
    let bad_alpha = OllivierRicciInput::new(id("space:g")).with_alpha(1.0);
    let store = build_space(&["a", "b"], &[("ab", "a", "b", None)]);
    assert!(ollivier_ricci_curvature(&store, &bad_alpha).is_err());
    assert!(ollivier_ricci_curvature(
        &store,
        &OllivierRicciInput::new(id("space:g")).with_alpha(-0.1)
    )
    .is_err());

    let bad_weight_store = build_space(&["a", "b"], &[("ab", "a", "b", Some(0.0))]);
    assert!(
        ollivier_ricci_curvature(&bad_weight_store, &OllivierRicciInput::new(id("space:g")))
            .is_err()
    );

    let bad_forman = FormanRicciInput::new(vec![id("a"), id("b")], vec![edge("aa", 0, 0)], vec![]);
    assert!(forman_ricci_curvature(&bad_forman).is_err());
    let bad_fw = FormanRicciInput::new(vec![id("a"), id("b")], vec![edge("ab", 0, 1)], vec![])
        .with_weights(vec![1.0, 0.0], vec![], vec![]);
    assert!(forman_ricci_curvature(&bad_fw).is_err());
}

#[test]
fn curvature_reports_are_deterministic_and_roundtrip_serde_json() {
    let f_rep = forman_ricci_curvature(&build_barbell_complex()).unwrap();
    let f_json = serde_json::to_string(&f_rep).unwrap();
    let f_dec: FormanRicciReport = serde_json::from_str(&f_json).unwrap();
    assert_eq!(f_rep, f_dec);
    let mut bad_f: serde_json::Value = serde_json::from_str(&f_json).unwrap();
    bad_f["unknown"] = serde_json::json!(true);
    assert!(serde_json::from_value::<FormanRicciReport>(bad_f).is_err());

    let store = build_space(
        &["a", "b", "c"],
        &[
            ("ab", "a", "b", None),
            ("bc", "b", "c", None),
            ("ca", "c", "a", None),
        ],
    );
    let o_rep = ollivier_ricci_curvature(&store, &OllivierRicciInput::new(id("space:g"))).unwrap();
    let o_json = serde_json::to_string(&o_rep).unwrap();
    let o_dec: OllivierRicciReport = serde_json::from_str(&o_json).unwrap();
    assert_eq!(o_rep, o_dec);
    let mut bad_o: serde_json::Value = serde_json::from_str(&o_json).unwrap();
    bad_o["unknown"] = serde_json::json!(true);
    assert!(serde_json::from_value::<OllivierRicciReport>(bad_o).is_err());
}

#[test]
fn forman_complete_k4_and_filled_square_match_theorem_2_2() {
    let cells = vec![id("v0"), id("v1"), id("v2"), id("v3")];
    let k4_edges = vec![
        edge("e01", 0, 1),
        edge("e02", 0, 2),
        edge("e03", 0, 3),
        edge("e12", 1, 2),
        edge("e13", 1, 3),
        edge("e23", 2, 3),
    ];
    let k4_faces = vec![
        OrientedFace {
            face_id: id("f012"),
            boundary_edges: vec![(0, 1), (3, 1), (1, -1)],
        },
        OrientedFace {
            face_id: id("f013"),
            boundary_edges: vec![(0, 1), (4, 1), (2, -1)],
        },
        OrientedFace {
            face_id: id("f023"),
            boundary_edges: vec![(1, 1), (5, 1), (2, -1)],
        },
        OrientedFace {
            face_id: id("f123"),
            boundary_edges: vec![(3, 1), (5, 1), (4, -1)],
        },
    ];
    let k4_rep =
        forman_ricci_curvature(&FormanRicciInput::new(cells.clone(), k4_edges, k4_faces)).unwrap();
    for &k in k4_rep.edge_curvatures.values() {
        assert!((k - 4.0).abs() < 1e-12, "K4 edge expected 4.0, got {k}");
    }

    let sq_edges = vec![
        edge("e01", 0, 1),
        edge("e12", 1, 2),
        edge("e23", 2, 3),
        edge("e30", 3, 0),
    ];
    let sq_faces = vec![OrientedFace {
        face_id: id("sq"),
        boundary_edges: vec![(0, 1), (1, 1), (2, 1), (3, 1)],
    }];
    let sq_rep = forman_ricci_curvature(&FormanRicciInput::new(cells, sq_edges, sq_faces)).unwrap();
    for &k in sq_rep.edge_curvatures.values() {
        assert!((k - 2.0).abs() < 1e-12, "square edge expected 2.0, got {k}");
    }
}

#[test]
fn pure_tree_has_negative_forman_and_ollivier_curvature() {
    let nodes = ["a", "b", "c", "d", "e", "f"];
    let edges = [
        ("ab", "a", "b", None),
        ("cb", "c", "b", None),
        ("bd", "b", "d", None),
        ("de", "d", "e", None),
        ("df", "d", "f", None),
    ];
    let store = build_space(&nodes, &edges);
    let o_rep = ollivier_ricci_curvature(
        &store,
        &OllivierRicciInput::new(id("space:g")).with_alpha(0.0),
    )
    .unwrap();
    assert!(o_rep.all_converged);
    assert!((o_rep.edge_curvatures[&id("bd")] - (-2.0 / 3.0)).abs() < 1e-3);

    let cells: Vec<Id> = nodes.iter().map(|&n| id(n)).collect();
    let f_edges = vec![
        edge("ab", 0, 1),
        edge("cb", 2, 1),
        edge("bd", 1, 3),
        edge("de", 3, 4),
        edge("df", 3, 5),
    ];
    let f_rep = forman_ricci_curvature(&FormanRicciInput::new(cells, f_edges, vec![])).unwrap();
    assert!((f_rep.edge_curvatures[&id("bd")] - (-2.0)).abs() < 1e-12);
    assert_eq!(f_rep.negative_bottlenecks[0].edge_id, id("bd"));
}

#[test]
fn ollivier_is_invariant_to_edge_insertion_order() {
    let edges_a = [
        ("e1", "a", "b", None),
        ("e2", "b", "c", None),
        ("e3", "c", "a", None),
        ("e4", "c", "d", None),
    ];
    let edges_b = [
        ("e4", "c", "d", None),
        ("e2", "b", "c", None),
        ("e3", "c", "a", None),
        ("e1", "a", "b", None),
    ];
    let rep_a = ollivier_ricci_curvature(
        &build_space(&["a", "b", "c", "d"], &edges_a),
        &OllivierRicciInput::new(id("space:g")),
    )
    .unwrap();
    let rep_b = ollivier_ricci_curvature(
        &build_space(&["d", "c", "b", "a"], &edges_b),
        &OllivierRicciInput::new(id("space:g")),
    )
    .unwrap();
    assert_eq!(rep_a, rep_b);
}

#[test]
fn forman_rejects_duplicates_and_bad_faces() {
    let dup_v = FormanRicciInput::new(vec![id("a"), id("a")], vec![], vec![]);
    assert!(forman_ricci_curvature(&dup_v).is_err());
    let dup_e = FormanRicciInput::new(
        vec![id("a"), id("b")],
        vec![edge("e", 0, 1), edge("e", 1, 0)],
        vec![],
    );
    assert!(forman_ricci_curvature(&dup_e).is_err());
    let bad_sign = FormanRicciInput::new(
        vec![id("a"), id("b")],
        vec![edge("e", 0, 1)],
        vec![OrientedFace {
            face_id: id("f"),
            boundary_edges: vec![(0, 2)],
        }],
    );
    assert!(forman_ricci_curvature(&bad_sign).is_err());
    let dup_face_edge = FormanRicciInput::new(
        vec![id("a"), id("b")],
        vec![edge("e", 0, 1)],
        vec![OrientedFace {
            face_id: id("f"),
            boundary_edges: vec![(0, 1), (0, -1)],
        }],
    );
    assert!(forman_ricci_curvature(&dup_face_edge).is_err());
    let bad_len = FormanRicciInput::new(vec![id("a"), id("b")], vec![], vec![]).with_weights(
        vec![1.0],
        vec![],
        vec![],
    );
    assert!(forman_ricci_curvature(&bad_len).is_err());

    // M1: duplicate face_id, < 3 edges, and unclosed boundary (B_1 * B_2 != 0).
    let tri_edges = vec![edge("e01", 0, 1), edge("e12", 1, 2), edge("e20", 2, 0)];
    let tri_cells = vec![id("v0"), id("v1"), id("v2")];
    let single_edge_face = FormanRicciInput::new(
        tri_cells.clone(),
        tri_edges.clone(),
        vec![OrientedFace {
            face_id: id("f1"),
            boundary_edges: vec![(0, 1)],
        }],
    );
    assert!(forman_ricci_curvature(&single_edge_face).is_err());

    let unclosed = FormanRicciInput::new(
        tri_cells.clone(),
        tri_edges.clone(),
        vec![OrientedFace {
            face_id: id("f_open"),
            boundary_edges: vec![(0, 1), (1, 1), (2, -1)],
        }],
    );
    assert!(forman_ricci_curvature(&unclosed).is_err());

    let dup_face_id = FormanRicciInput::new(
        tri_cells,
        tri_edges,
        vec![
            OrientedFace {
                face_id: id("f_dup"),
                boundary_edges: vec![(0, 1), (1, 1), (2, 1)],
            },
            OrientedFace {
                face_id: id("f_dup"),
                boundary_edges: vec![(0, -1), (2, -1), (1, -1)],
            },
        ],
    );
    assert!(forman_ricci_curvature(&dup_face_id).is_err());
}

#[test]
fn forman_extreme_edge_weights_avoid_overflow_and_underflow() {
    let cells = vec![id("a"), id("b"), id("c")];
    let edges = vec![edge("ab", 0, 1), edge("bc", 1, 2)];
    for scale in [1e200, 1e-200] {
        let input = FormanRicciInput::new(cells.clone(), edges.clone(), vec![]).with_weights(
            vec![1.0, 1.0, 1.0],
            vec![scale, scale],
            vec![],
        );
        let rep = forman_ricci_curvature(&input).unwrap();
        for &k in rep.edge_curvatures.values() {
            assert!((k - 1.0).abs() < 1e-12, "scale={scale}, got {k}");
        }
        assert!((rep.mean_curvature - 1.0).abs() < 1e-12);
        assert!(rep.vertex_curvatures.values().all(|v| v.is_finite()));
    }
    let tri_edges = vec![edge("e01", 0, 1), edge("e12", 1, 2), edge("e20", 2, 0)];
    let tri_faces = vec![OrientedFace {
        face_id: id("f"),
        boundary_edges: vec![(0, 1), (1, 1), (2, 1)],
    }];
    let scaled_tri = FormanRicciInput::new(cells, tri_edges, tri_faces).with_weights(
        vec![1.0, 1.0, 1.0],
        vec![1e200, 1e200, 1e200],
        vec![1e200],
    );
    let rep = forman_ricci_curvature(&scaled_tri).unwrap();
    assert!(rep.edge_curvatures.values().all(|v| v.is_finite()));
}

#[test]
fn ollivier_projection_handles_directed_parallel_and_self_loops() {
    let mut store = InMemorySpaceStore::new();
    let sp = id("space:proj");
    store.create_space(Space::new(sp.clone(), "proj")).unwrap();
    for v in ["a", "b", "c"] {
        store
            .insert_cell(Cell::new(id(v), sp.clone(), 0, "node"))
            .unwrap();
    }
    // Directed edges + parallel edges (min weight & id tie-break) + self-loop.
    for (eid, u, v, w, orient) in [
        ("loop", "a", "a", 1.0, IncidenceOrientation::Undirected),
        ("ab_heavy", "a", "b", 5.0, IncidenceOrientation::Directed),
        ("ab_z", "b", "a", 1.0, IncidenceOrientation::Directed),
        ("ab_a", "a", "b", 1.0, IncidenceOrientation::Directed),
        ("bc", "b", "c", 1.0, IncidenceOrientation::Directed),
        ("ca", "c", "a", 1.0, IncidenceOrientation::Directed),
    ] {
        store
            .insert_incidence(
                Incidence::new(id(eid), sp.clone(), id(u), id(v), "rel", orient).with_weight(w),
            )
            .unwrap();
    }
    let rep =
        ollivier_ricci_curvature(&store, &OllivierRicciInput::new(sp).with_alpha(0.0)).unwrap();
    assert_eq!(rep.edge_curvatures.len(), 3);
    assert!(!rep.edge_curvatures.contains_key(&id("loop")));
    assert!(rep.edge_curvatures.contains_key(&id("ab_a")));
    assert!(!rep.edge_curvatures.contains_key(&id("ab_z")));
    assert!(!rep.edge_curvatures.contains_key(&id("ab_heavy")));
    for &k in rep.edge_curvatures.values() {
        assert!((k - 0.5).abs() < 1e-2, "triangle curvature got {k}");
    }
}

#[test]
fn forman_witness_cutoff_excludes_zero_curvature_edges() {
    let cells = vec![id("a"), id("b"), id("c")];
    let edges = vec![edge("ab", 0, 1), edge("bc", 1, 2)];
    let rep = forman_ricci_curvature(&FormanRicciInput::new(cells, edges, vec![])).unwrap();
    // Each edge on P3 has F = 2 - 1 = 1.0 (> DEFAULT_WITNESS_TOLERANCE); add star with F = 0.0.
    assert!((rep.edge_curvatures[&id("ab")] - 1.0).abs() < 1e-12);
    let star_cells = vec![id("r"), id("x"), id("y"), id("z")];
    let star_edges = vec![edge("rx", 0, 1), edge("ry", 0, 2), edge("rz", 0, 3)];
    let star =
        forman_ricci_curvature(&FormanRicciInput::new(star_cells, star_edges, vec![])).unwrap();
    assert!(star.negative_bottlenecks.is_empty());
    assert!(star.positive_cores.is_empty());
}

#[test]
fn forman_mixed_scale_face_penalty_matches_exact_log_domain_value() {
    // F5 counterexample: filled square with mixed extreme scales.
    // Exact penalty for e01 against opposite edge e23 is (1e-100/1e180)*sqrt(1e-100*1e240) = 1e-210.
    // Exact F(e01) = 2*1e-220 - 1e-210 ≈ -1e-210 (old code underflowed to +2e-220).
    let cells = vec![id("v0"), id("v1"), id("v2"), id("v3")];
    let edges = vec![
        edge("e01", 0, 1),
        edge("e12", 1, 2),
        edge("e23", 2, 3),
        edge("e30", 3, 0),
    ];
    let faces = vec![OrientedFace {
        face_id: id("sq"),
        boundary_edges: vec![(0, 1), (1, 1), (2, 1), (3, 1)],
    }];
    let input = FormanRicciInput::new(cells, edges, faces).with_weights(
        vec![1e-220, 1e-220, 1e-220, 1e-220],
        vec![1e-100, 1e-100, 1e240, 1e-100],
        vec![1e180],
    );
    let rep = forman_ricci_curvature(&input).unwrap();
    let k = rep.edge_curvatures[&id("e01")];
    let expected = 2e-220 - 1e-210;
    assert!(
        ((k - expected) / expected).abs() < 1e-12,
        "expected {expected:e}, got {k:e}"
    );
}

#[test]
fn forman_rejects_disconnected_and_figure_eight_closed_face_boundaries() {
    // F6: two disconnected triangles have B1*B2 == 0 but are not a single simple polygon.
    let disc_cells: Vec<Id> = ["a", "b", "c", "d", "e", "f"].into_iter().map(id).collect();
    let disc_edges = vec![
        edge("ab", 0, 1),
        edge("bc", 1, 2),
        edge("ca", 2, 0),
        edge("de", 3, 4),
        edge("ef", 4, 5),
        edge("fd", 5, 3),
    ];
    let disc_face = FormanRicciInput::new(
        disc_cells,
        disc_edges,
        vec![OrientedFace {
            face_id: id("two_tris"),
            boundary_edges: vec![(0, 1), (1, 1), (2, 1), (3, 1), (4, 1), (5, 1)],
        }],
    );
    assert!(forman_ricci_curvature(&disc_face).is_err());

    // F6: figure-eight sharing vertex `a` (degree 4) has B1*B2 == 0 but is not a simple polygon.
    let fig_cells: Vec<Id> = ["a", "b", "c", "d", "e"].into_iter().map(id).collect();
    let fig_edges = vec![
        edge("ab", 0, 1),
        edge("bc", 1, 2),
        edge("ca", 2, 0),
        edge("ad", 0, 3),
        edge("de", 3, 4),
        edge("ea", 4, 0),
    ];
    let fig_face = FormanRicciInput::new(
        fig_cells,
        fig_edges,
        vec![OrientedFace {
            face_id: id("fig8"),
            boundary_edges: vec![(0, 1), (1, 1), (2, 1), (3, 1), (4, 1), (5, 1)],
        }],
    );
    assert!(forman_ricci_curvature(&fig_face).is_err());
}

#[test]
fn witness_tolerance_boundary_is_strict_for_both_signs() {
    use super::curvature::{build_witness_lists, CurvatureEdgeWitness, DEFAULT_WITNESS_TOLERANCE};
    let t = DEFAULT_WITNESS_TOLERANCE;
    let make = |name: &str, k: f64| CurvatureEdgeWitness {
        edge_id: id(name),
        from_cell_id: id("u"),
        to_cell_id: id("v"),
        curvature: k,
    };
    let all = vec![
        make("n_above", -2.0 * t),
        make("n_at", -t),
        make("n_below", -0.5 * t),
        make("zero", 0.0),
        make("p_below", 0.5 * t),
        make("p_at", t),
        make("p_above", 2.0 * t),
    ];
    let (neg, pos) = build_witness_lists(&all, 10);
    assert_eq!(neg.len(), 1);
    assert_eq!(neg[0].edge_id, id("n_above"));
    assert_eq!(pos.len(), 1);
    assert_eq!(pos[0].edge_id, id("p_above"));
}

#[test]
fn forman_preserves_exact_cancellation_for_g3_counterexamples() {
    // G3(A): triangle with w_v = 1e12, w_e = 1 has exact F = 0 and no witnesses.
    let tri_cells = vec![id("a"), id("b"), id("c")];
    let tri_edges = vec![edge("ab", 0, 1), edge("bc", 1, 2), edge("ca", 2, 0)];
    let tri = FormanRicciInput::new(tri_cells, tri_edges, vec![]).with_weights(
        vec![1e12, 1e12, 1e12],
        vec![1.0, 1.0, 1.0],
        vec![],
    );
    let tri_rep = forman_ricci_curvature(&tri).unwrap();
    for &k in tri_rep.edge_curvatures.values() {
        assert_eq!(k, 0.0, "expected exact 0.0, got {k:e}");
    }
    assert!(tri_rep.negative_bottlenecks.is_empty());
    assert!(tri_rep.positive_cores.is_empty());

    // G3(B): filled square with w_v = 1, w_e = w_f = 1e20 has exact F = 2.0.
    let sq_cells = vec![id("v0"), id("v1"), id("v2"), id("v3")];
    let sq_edges = vec![
        edge("e01", 0, 1),
        edge("e12", 1, 2),
        edge("e23", 2, 3),
        edge("e30", 3, 0),
    ];
    let sq_faces = vec![OrientedFace {
        face_id: id("sq"),
        boundary_edges: vec![(0, 1), (1, 1), (2, 1), (3, 1)],
    }];
    let sq = FormanRicciInput::new(sq_cells, sq_edges, sq_faces).with_weights(
        vec![1.0, 1.0, 1.0, 1.0],
        vec![1e20, 1e20, 1e20, 1e20],
        vec![1e20],
    );
    let sq_rep = forman_ricci_curvature(&sq).unwrap();
    for &k in sq_rep.edge_curvatures.values() {
        assert_eq!(k, 2.0, "expected exact 2.0, got {k:e}");
    }
}

#[test]
fn forman_avoids_subnormal_intermediate_and_intra_group_cancellation() {
    // R4-03: filled square where direct (w_e/w_f)*sqrt(w_e) hits a subnormal intermediate.
    let sq_cells = vec![id("v0"), id("v1"), id("v2"), id("v3")];
    let sq_edges = vec![
        edge("e01", 0, 1),
        edge("e12", 1, 2),
        edge("e23", 2, 3),
        edge("e30", 3, 0),
    ];
    let sq_faces = vec![OrientedFace {
        face_id: id("sq"),
        boundary_edges: vec![(0, 1), (1, 1), (2, 1), (3, 1)],
    }];
    let subnormal_sq = FormanRicciInput::new(sq_cells, sq_edges, sq_faces).with_weights(
        vec![2e-209, 2e-209, 2e-209, 2e-209],
        vec![1e-100, 1e-100, 1e230, 1e-100],
        vec![3e173],
    );
    let rep_sq = forman_ricci_curvature(&subnormal_sq).unwrap();
    let k01 = rep_sq.edge_curvatures[&id("e01")];
    let expected_sq = 4e-209 - (1e-208 / 3.0);
    assert!(k01 > 0.0, "expected positive curvature, got {k01:e}");
    assert!(
        ((k01 - expected_sq) / expected_sq).abs() < 1e-12,
        "expected {expected_sq:e}, got {k01:e}"
    );

    // R4-04: 3-vertex path a-b-c with unit edges, w_a=w_c=1, w_b=1e20 -> exact F(ab) = 1.0.
    let path_cells = vec![id("a"), id("b"), id("c")];
    let path_edges = vec![edge("ab", 0, 1), edge("bc", 1, 2)];
    let path = FormanRicciInput::new(path_cells, path_edges, vec![]).with_weights(
        vec![1.0, 1e20, 1.0],
        vec![1.0, 1.0],
        vec![],
    );
    let rep_path = forman_ricci_curvature(&path).unwrap();
    for &k in rep_path.edge_curvatures.values() {
        assert_eq!(k, 1.0, "expected exact 1.0, got {k:e}");
    }
}

#[test]
fn forman_near_equal_weights_preserve_small_sqrt_ratio_difference() {
    // R5-04: path a-b-c with w_a=w_c=1, w_b=1e20, w_ab=1+eps, w_bc=1.
    // Exact F(ab) = 1 - 1e20 * eps / (1 + sqrt(1 + eps)) ≈ -11101.230246251565.
    let cells = vec![id("a"), id("b"), id("c")];
    let edges = vec![edge("ab", 0, 1), edge("bc", 1, 2)];
    let input = FormanRicciInput::new(cells, edges, vec![]).with_weights(
        vec![1.0, 1e20, 1.0],
        vec![1.0 + f64::EPSILON, 1.0],
        vec![],
    );
    let rep = forman_ricci_curvature(&input).unwrap();
    let k_ab = rep.edge_curvatures[&id("ab")];
    let expected_ab = 1.0 - 1e20 * f64::EPSILON / (1.0 + (1.0 + f64::EPSILON).sqrt());
    assert!(k_ab < 0.0, "expected negative curvature, got {k_ab}");
    assert!(
        ((k_ab - expected_ab) / expected_ab).abs() < 1e-12,
        "expected {expected_ab}, got {k_ab}"
    );
    let k_bc = rep.edge_curvatures[&id("bc")];
    let expected_bc = 1.0 + 1e20 * f64::EPSILON / (1.0 + (1.0 + f64::EPSILON).sqrt());
    assert!(
        ((k_bc - expected_bc) / expected_bc).abs() < 1e-12,
        "expected {expected_bc}, got {k_bc}"
    );

    // R6-02(A): subnormal exact Sterbenz diff at min normal scale 2^-1022.
    let min_norm = f64::MIN_POSITIVE;
    let sub_diff = f64::from_bits(1);
    let low_input = FormanRicciInput::new(
        vec![id("a"), id("b"), id("c")],
        vec![edge("ab", 0, 1), edge("bc", 1, 2)],
        vec![],
    )
    .with_weights(
        vec![1.0, 1e20, 1.0],
        vec![min_norm + sub_diff, min_norm],
        vec![],
    );
    let low_rep = forman_ricci_curvature(&low_input).unwrap();
    let k_low = low_rep.edge_curvatures[&id("ab")];
    assert!(
        ((k_low - expected_ab) / expected_ab).abs() < 1e-12,
        "2^-1022 scale expected {expected_ab}, got {k_low}"
    );

    // R6-02(B): huge scale 2^1023 where sqrt(y) * (sqrt(x) + sqrt(y)) overflows.
    let huge = 2.0_f64.powi(1023);
    let high_input = FormanRicciInput::new(
        vec![id("a"), id("b"), id("c")],
        vec![edge("ab", 0, 1), edge("bc", 1, 2)],
        vec![],
    )
    .with_weights(
        vec![1.0, 1e20, 1.0],
        vec![huge * (1.0 + f64::EPSILON), huge],
        vec![],
    );
    let high_rep = forman_ricci_curvature(&high_input).unwrap();
    let k_high = high_rep.edge_curvatures[&id("ab")];
    assert!(
        ((k_high - expected_ab) / expected_ab).abs() < 1e-12,
        "2^1023 scale expected {expected_ab}, got {k_high}"
    );
}

#[test]
fn forman_filled_square_near_equal_face_parallel_preserves_precision() {
    // R6-02(C): filled square near-equal face-parallel term.
    let w_e = 1e20_f64;
    let w_other = w_e * (1.0 + f64::EPSILON);
    let t = (w_other - w_e) / w_e;
    let sq_input = FormanRicciInput::new(
        vec![id("v0"), id("v1"), id("v2"), id("v3")],
        vec![
            edge("e01", 0, 1),
            edge("e12", 1, 2),
            edge("e23", 2, 3),
            edge("e30", 3, 0),
        ],
        vec![OrientedFace {
            face_id: id("sq"),
            boundary_edges: vec![(0, 1), (1, 1), (2, 1), (3, 1)],
        }],
    )
    .with_weights(
        vec![1.0, 1.0, 1.0, 1.0],
        vec![w_e, w_e, w_other, w_e],
        vec![w_e],
    );
    let sq_rep = forman_ricci_curvature(&sq_input).unwrap();
    let k01 = sq_rep.edge_curvatures[&id("e01")];
    let expected_sq = 2.0 - w_e * t / (1.0 + (1.0 + t).sqrt());
    assert!(
        ((k01 - expected_sq) / expected_sq).abs() < 1e-12,
        "filled square near-equal expected {expected_sq}, got {k01}"
    );
}
