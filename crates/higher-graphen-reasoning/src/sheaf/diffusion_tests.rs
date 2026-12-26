use super::diffusion::{
    assemble_sheaf_laplacian, evaluate_real_sheaf_energy, solve_sheaf_diffusion, RealCellularSheaf,
    RealEdgeRestriction, RealMatrix, SheafDiffusionConfig, SheafDiffusionInput,
    SheafDiffusionReport, SheafSolverKind,
};
use crate::obstruction::ObstructionType;
use higher_graphen_core::Id;
use std::collections::BTreeMap;
use std::f64::consts::PI;

fn id(s: &str) -> Id {
    Id::new(s).expect("valid id")
}

fn edge(
    eid: &str,
    from: &str,
    to: &str,
    from_matrix: RealMatrix,
    to_matrix: RealMatrix,
) -> RealEdgeRestriction {
    RealEdgeRestriction {
        edge_id: id(eid),
        from_vertex: id(from),
        to_vertex: id(to),
        from_matrix,
        to_matrix,
    }
}

fn assert_vec_close(actual: &[f64], expected: &[f64], tol: f64) {
    assert_eq!(actual.len(), expected.len());
    for (a, e) in actual.iter().zip(expected.iter()) {
        assert!((a - e).abs() < tol, "expected {e}, got {a}");
    }
}

fn consistent_rotation_scaling_sheaf() -> RealCellularSheaf {
    // 3-cycle u -> v -> w -> u with 2D rotation holonomy R(2π/3)^3 = I and scaling 2 * 0.5 * 1 = 1.
    let rot = RealMatrix::rotation_2d(2.0 * PI / 3.0).expect("rotation");
    let eye = RealMatrix::identity(2);
    // e1: 2 * R(2π/3) x_u = x_v
    let f_e1_from =
        RealMatrix::from_row_major(2, 2, rot.data.iter().map(|v| 2.0 * v).collect()).expect("mat");
    // e2: 0.5 * R(2π/3) x_v = x_w
    let f_e2_from =
        RealMatrix::from_row_major(2, 2, rot.data.iter().map(|v| 0.5 * v).collect()).expect("mat");
    RealCellularSheaf {
        space_id: id("space:rot_consistent"),
        vertex_stalk_dims: BTreeMap::from([(id("u"), 2), (id("v"), 2), (id("w"), 2)]),
        edge_stalk_dims: BTreeMap::from([(id("e1"), 2), (id("e2"), 2), (id("e3"), 2)]),
        restrictions: vec![
            edge("e1", "u", "v", f_e1_from, eye.clone()),
            edge("e2", "v", "w", f_e2_from, eye.clone()),
            edge("e3", "w", "u", rot, eye),
        ],
    }
}

fn frustrated_sign_flip_triangle() -> RealCellularSheaf {
    let one = RealMatrix::identity(1);
    let neg = RealMatrix::scale(1, -1.0).expect("neg");
    RealCellularSheaf {
        space_id: id("space:sign_flip"),
        vertex_stalk_dims: BTreeMap::from([(id("u"), 1), (id("v"), 1), (id("w"), 1)]),
        edge_stalk_dims: BTreeMap::from([(id("e1"), 1), (id("e2"), 1), (id("e3"), 1)]),
        restrictions: vec![
            edge("e1", "u", "v", one.clone(), one.clone()),
            edge("e2", "v", "w", one.clone(), one.clone()),
            edge("e3", "w", "u", one, neg),
        ],
    }
}

#[test]
fn laplacian_is_symmetric_and_matches_dirichlet_energy() {
    let sheaf = RealCellularSheaf {
        space_id: id("space:lap"),
        vertex_stalk_dims: BTreeMap::from([(id("a"), 2), (id("b"), 3)]),
        edge_stalk_dims: BTreeMap::from([(id("e1"), 2), (id("loop"), 2)]),
        restrictions: vec![
            edge(
                "e1",
                "a",
                "b",
                RealMatrix::rotation_2d(0.7).expect("rot"),
                RealMatrix::projection(3, &[0, 2]).expect("proj"),
            ),
            edge(
                "loop",
                "a",
                "a",
                RealMatrix::identity(2),
                RealMatrix::scale(2, -1.0).expect("scale"),
            ),
        ],
    };
    let lap = assemble_sheaf_laplacian(&sheaf).expect("laplacian");
    let n = lap.matrix.rows;
    assert_eq!(n, 5);
    for i in 0..n {
        for j in 0..n {
            assert!((lap.matrix.get(i, j) - lap.matrix.get(j, i)).abs() < 1e-12);
        }
    }
    let x = vec![1.0, -2.0, 0.5, 4.0, -1.5];
    let q = lap.quadratic_form(&x).expect("quad");
    assert!(q >= 0.0);
    let assignment = BTreeMap::from([(id("a"), vec![1.0, -2.0]), (id("b"), vec![0.5, 4.0, -1.5])]);
    let energy = evaluate_real_sheaf_energy(&sheaf, &assignment).expect("energy");
    assert!((q - energy.total_energy).abs() < 1e-11);
}

#[test]
fn consistent_rotation_scaling_sheaf_converges_to_zero_energy() {
    let sheaf = consistent_rotation_scaling_sheaf();
    let pins = BTreeMap::from([(id("u"), vec![1.0, 0.0])]);
    for solver in [
        SheafSolverKind::DampedDiffusion,
        SheafSolverKind::ConjugateGradient,
    ] {
        let rep = solve_sheaf_diffusion(&SheafDiffusionInput {
            sheaf: sheaf.clone(),
            initial_assignment: BTreeMap::new(),
            dirichlet_pins: pins.clone(),
            config: SheafDiffusionConfig {
                solver,
                max_iterations: 5000,
                tolerance: 1e-10,
                ..SheafDiffusionConfig::default()
            },
        })
        .expect("solve");
        assert!(rep.converged);
        assert!(rep.dirichlet_energy < 1e-10);
        assert!(rep.obstructions.is_empty());
        assert_vec_close(&rep.stalk_values[&id("u")], &[1.0, 0.0], 1e-12);
        let s3 = 3.0_f64.sqrt();
        assert_vec_close(&rep.stalk_values[&id("v")], &[-1.0, s3], 1e-8);
        assert_vec_close(&rep.stalk_values[&id("w")], &[-0.5, -0.5 * s3], 1e-8);
    }
}

#[test]
fn projection_harmonic_extension_preserves_uncoupled_coordinate() {
    let sheaf = RealCellularSheaf {
        space_id: id("space:proj"),
        vertex_stalk_dims: BTreeMap::from([(id("u"), 2), (id("v"), 2)]),
        edge_stalk_dims: BTreeMap::from([(id("e1"), 1)]),
        restrictions: vec![edge(
            "e1",
            "u",
            "v",
            RealMatrix::projection(2, &[0]).expect("proj"),
            RealMatrix::projection(2, &[0]).expect("proj"),
        )],
    };
    let rep = solve_sheaf_diffusion(&SheafDiffusionInput {
        sheaf,
        initial_assignment: BTreeMap::from([(id("v"), vec![99.0, 7.25])]),
        dirichlet_pins: BTreeMap::from([(id("u"), vec![3.0, -5.0])]),
        config: SheafDiffusionConfig::default(),
    })
    .expect("solve");
    assert!(rep.converged);
    assert!(rep.dirichlet_energy < 1e-12);
    assert_vec_close(&rep.stalk_values[&id("v")], &[3.0, 7.25], 1e-10);
}

#[test]
fn frustrated_sign_flip_triangle_matches_exact_harmonic_energy_and_emits_obstruction() {
    let sheaf = frustrated_sign_flip_triangle();
    let pins = BTreeMap::from([(id("u"), vec![1.0])]);
    for solver in [
        SheafSolverKind::DampedDiffusion,
        SheafSolverKind::ConjugateGradient,
    ] {
        let rep = solve_sheaf_diffusion(&SheafDiffusionInput {
            sheaf: sheaf.clone(),
            initial_assignment: BTreeMap::new(),
            dirichlet_pins: pins.clone(),
            config: SheafDiffusionConfig {
                solver,
                max_iterations: 2000,
                tolerance: 1e-10,
                obstruction_eps: 1e-6,
                ..SheafDiffusionConfig::default()
            },
        })
        .expect("solve");
        assert!(rep.converged);
        assert!((rep.dirichlet_energy - 4.0 / 3.0).abs() < 1e-9);
        assert_vec_close(&rep.stalk_values[&id("u")], &[1.0], 1e-12);
        assert_vec_close(&rep.stalk_values[&id("v")], &[1.0 / 3.0], 1e-8);
        assert_vec_close(&rep.stalk_values[&id("w")], &[-1.0 / 3.0], 1e-8);
        assert_eq!(rep.edge_disagreements.len(), 3);
        for w in &rep.edge_disagreements {
            assert!((w.norm - 2.0 / 3.0).abs() < 1e-8);
        }
        assert_eq!(rep.obstructions.len(), 1);
        assert_eq!(
            rep.obstructions[0].obstruction_type,
            ObstructionType::FailedGluing
        );
        assert_eq!(rep.obstructions[0].location_cell_ids.len(), 3);
    }
}

#[test]
fn incompatible_rotation_cycle_retains_positive_energy_and_emits_obstruction() {
    let rot_half_pi = RealMatrix::rotation_2d(PI / 2.0).expect("rot");
    let eye = RealMatrix::identity(2);
    let sheaf = RealCellularSheaf {
        space_id: id("space:rot_frust"),
        vertex_stalk_dims: BTreeMap::from([(id("u"), 2), (id("v"), 2), (id("w"), 2)]),
        edge_stalk_dims: BTreeMap::from([(id("e1"), 2), (id("e2"), 2), (id("e3"), 2)]),
        restrictions: vec![
            edge("e1", "u", "v", eye.clone(), eye.clone()),
            edge("e2", "v", "w", eye.clone(), eye.clone()),
            edge("e3", "w", "u", rot_half_pi, eye),
        ],
    };
    let rep = solve_sheaf_diffusion(&SheafDiffusionInput {
        sheaf,
        initial_assignment: BTreeMap::new(),
        dirichlet_pins: BTreeMap::from([(id("u"), vec![1.0, 0.0])]),
        config: SheafDiffusionConfig::default(),
    })
    .expect("solve");
    assert!(rep.converged);
    // Exact minimum over 3 edges with holonomy R(π/2): ||u - R(π/2)u||^2 / 3 = 2/3.
    assert!((rep.dirichlet_energy - 2.0 / 3.0).abs() < 1e-8);
    assert_vec_close(&rep.stalk_values[&id("u")], &[1.0, 0.0], 1e-12);
    assert_eq!(rep.obstructions.len(), 1);
}

#[test]
fn disagreement_witnesses_are_localized_and_sorted_descending() {
    let one = RealMatrix::identity(1);
    let sheaf = RealCellularSheaf {
        space_id: id("space:line"),
        vertex_stalk_dims: BTreeMap::from([(id("a"), 1), (id("b"), 1), (id("c"), 1), (id("d"), 1)]),
        edge_stalk_dims: BTreeMap::from([(id("ab"), 1), (id("bc"), 1), (id("cd"), 1)]),
        restrictions: vec![
            edge("cd", "c", "d", one.clone(), one.clone()),
            edge("bc", "b", "c", one.clone(), one.clone()),
            edge("ab", "a", "b", one.clone(), one),
        ],
    };
    let rep = solve_sheaf_diffusion(&SheafDiffusionInput {
        sheaf,
        initial_assignment: BTreeMap::new(),
        dirichlet_pins: BTreeMap::from([
            (id("a"), vec![0.0]),
            (id("b"), vec![0.0]),
            (id("c"), vec![1.0]),
            (id("d"), vec![1.0]),
        ]),
        config: SheafDiffusionConfig::default(),
    })
    .expect("solve");
    assert!(rep.converged);
    assert_eq!(rep.iterations_used, 0);
    assert!((rep.dirichlet_energy - 1.0).abs() < 1e-12);
    assert_eq!(rep.edge_disagreements[0].edge_id, id("bc"));
    assert!((rep.edge_disagreements[0].norm - 1.0).abs() < 1e-12);
    assert_eq!(rep.obstructions[0].location_cell_ids, vec![id("bc")]);
}

#[test]
fn self_loop_and_empty_sheaf_behave_cleanly() {
    let empty = solve_sheaf_diffusion(&SheafDiffusionInput {
        sheaf: RealCellularSheaf {
            space_id: id("space:empty"),
            vertex_stalk_dims: BTreeMap::new(),
            edge_stalk_dims: BTreeMap::new(),
            restrictions: Vec::new(),
        },
        initial_assignment: BTreeMap::new(),
        dirichlet_pins: BTreeMap::new(),
        config: SheafDiffusionConfig::default(),
    })
    .expect("empty");
    assert!(empty.converged);
    assert_eq!(empty.dirichlet_energy, 0.0);
    assert!(empty.obstructions.is_empty());

    let loop_sheaf = RealCellularSheaf {
        space_id: id("space:loop"),
        vertex_stalk_dims: BTreeMap::from([(id("u"), 2)]),
        edge_stalk_dims: BTreeMap::from([(id("e"), 2)]),
        restrictions: vec![edge(
            "e",
            "u",
            "u",
            RealMatrix::identity(2),
            RealMatrix::scale(2, -1.0).expect("scale"),
        )],
    };
    let unpinned = solve_sheaf_diffusion(&SheafDiffusionInput {
        sheaf: loop_sheaf.clone(),
        initial_assignment: BTreeMap::from([(id("u"), vec![1.0, -2.0])]),
        dirichlet_pins: BTreeMap::new(),
        config: SheafDiffusionConfig {
            solver: SheafSolverKind::DampedDiffusion,
            ..SheafDiffusionConfig::default()
        },
    })
    .expect("unpinned");
    assert!(unpinned.converged);
    assert_vec_close(&unpinned.stalk_values[&id("u")], &[0.0, 0.0], 1e-9);
    assert!(unpinned.obstructions.is_empty());

    let pinned = solve_sheaf_diffusion(&SheafDiffusionInput {
        sheaf: loop_sheaf,
        initial_assignment: BTreeMap::new(),
        dirichlet_pins: BTreeMap::from([(id("u"), vec![1.0, 0.0])]),
        config: SheafDiffusionConfig::default(),
    })
    .expect("pinned");
    assert!((pinned.dirichlet_energy - 4.0).abs() < 1e-12);
    assert_eq!(pinned.obstructions.len(), 1);
}

#[test]
fn validation_rejects_dimension_mismatches_and_invalid_params() {
    assert!(RealMatrix::from_row_major(2, 2, vec![1.0, 2.0]).is_err());
    assert!(RealMatrix::from_row_major(1, 1, vec![f64::NAN]).is_err());
    assert!(RealMatrix::projection(2, &[2]).is_err());

    let bad_shape = RealCellularSheaf {
        space_id: id("space:bad"),
        vertex_stalk_dims: BTreeMap::from([(id("u"), 2), (id("v"), 1)]),
        edge_stalk_dims: BTreeMap::from([(id("e"), 1)]),
        restrictions: vec![edge(
            "e",
            "u",
            "v",
            RealMatrix::identity(1),
            RealMatrix::identity(1),
        )],
    };
    assert!(assemble_sheaf_laplacian(&bad_shape).is_err());

    let valid = frustrated_sign_flip_triangle();
    let bad_pin = SheafDiffusionInput {
        sheaf: valid.clone(),
        initial_assignment: BTreeMap::new(),
        dirichlet_pins: BTreeMap::from([(id("u"), vec![1.0, 2.0])]),
        config: SheafDiffusionConfig::default(),
    };
    assert!(solve_sheaf_diffusion(&bad_pin).is_err());

    let bad_damping = SheafDiffusionInput {
        sheaf: valid.clone(),
        initial_assignment: BTreeMap::new(),
        dirichlet_pins: BTreeMap::new(),
        config: SheafDiffusionConfig {
            damping: 1.5,
            ..SheafDiffusionConfig::default()
        },
    };
    assert!(solve_sheaf_diffusion(&bad_damping).is_err());

    let bad_step = SheafDiffusionInput {
        sheaf: valid,
        initial_assignment: BTreeMap::new(),
        dirichlet_pins: BTreeMap::new(),
        config: SheafDiffusionConfig {
            solver: SheafSolverKind::DampedDiffusion,
            step_size: Some(0.0),
            ..SheafDiffusionConfig::default()
        },
    };
    assert!(solve_sheaf_diffusion(&bad_step).is_err());
}

#[test]
fn validation_rejects_duplicate_edges_and_unknown_vertices() {
    let one = RealMatrix::identity(1);
    let dup = RealCellularSheaf {
        space_id: id("space:dup"),
        vertex_stalk_dims: BTreeMap::from([(id("u"), 1), (id("v"), 1)]),
        edge_stalk_dims: BTreeMap::from([(id("e"), 1)]),
        restrictions: vec![
            edge("e", "u", "v", one.clone(), one.clone()),
            edge("e", "u", "v", one.clone(), one),
        ],
    };
    assert!(assemble_sheaf_laplacian(&dup).is_err());

    let valid = frustrated_sign_flip_triangle();
    let bad_init = SheafDiffusionInput {
        sheaf: valid,
        initial_assignment: BTreeMap::from([(id("missing"), vec![1.0])]),
        dirichlet_pins: BTreeMap::new(),
        config: SheafDiffusionConfig::default(),
    };
    assert!(solve_sheaf_diffusion(&bad_init).is_err());
}

#[test]
fn serde_roundtrip_and_determinism_under_edge_permutation() {
    let sheaf_a = frustrated_sign_flip_triangle();
    let mut sheaf_b = sheaf_a.clone();
    sheaf_b.restrictions.reverse();

    let input_a = SheafDiffusionInput {
        sheaf: sheaf_a,
        initial_assignment: BTreeMap::new(),
        dirichlet_pins: BTreeMap::from([(id("u"), vec![1.0])]),
        config: SheafDiffusionConfig::default(),
    };
    let input_b = SheafDiffusionInput {
        sheaf: sheaf_b,
        ..input_a.clone()
    };
    let rep_a = solve_sheaf_diffusion(&input_a).expect("a");
    let rep_b = solve_sheaf_diffusion(&input_b).expect("b");
    assert_eq!(rep_a, rep_b);

    let input_json = serde_json::to_string(&input_a).expect("ser input");
    let input_rt: SheafDiffusionInput = serde_json::from_str(&input_json).expect("de input");
    assert_eq!(input_a, input_rt);

    let rep_json = serde_json::to_string(&rep_a).expect("ser rep");
    let rep_rt: SheafDiffusionReport = serde_json::from_str(&rep_json).expect("de rep");
    assert_eq!(rep_a.stalk_values, rep_rt.stalk_values);
    assert_eq!(rep_a.solver, rep_rt.solver);
    assert_eq!(rep_a.converged, rep_rt.converged);
    assert_eq!(rep_a.iterations_used, rep_rt.iterations_used);
    assert_eq!(rep_a.has_pins, rep_rt.has_pins);
    assert_eq!(rep_a.obstructions, rep_rt.obstructions);
    assert_eq!(rep_a.effective_step_size, rep_rt.effective_step_size);
    assert!((rep_a.dirichlet_energy - rep_rt.dirichlet_energy).abs() < 1e-15);
    assert!((rep_a.residual_norm - rep_rt.residual_norm).abs() < 1e-15);
    assert_eq!(
        rep_a.edge_disagreements.len(),
        rep_rt.edge_disagreements.len()
    );
    for (wa, wb) in rep_a
        .edge_disagreements
        .iter()
        .zip(rep_rt.edge_disagreements.iter())
    {
        assert_eq!(wa.edge_id, wb.edge_id);
        assert!((wa.norm - wb.norm).abs() < 1e-15);
        assert!((wa.squared_norm - wb.squared_norm).abs() < 1e-15);
    }

    let unknown_cfg = serde_json::from_str::<SheafDiffusionConfig>(
        r#"{"solver":"conjugate_gradient","extra":true}"#,
    );
    assert!(unknown_cfg.is_err());
}
