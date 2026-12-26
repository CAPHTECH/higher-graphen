use crate::obstruction::ObstructionType;
use crate::sheaf::{
    assemble_sheaf_laplacian, evaluate_real_sheaf_energy, solve_sheaf_diffusion, RealCellularSheaf,
    RealEdgeRestriction, RealMatrix, SheafDiffusionConfig, SheafDiffusionInput,
    SheafDiffusionReport, SheafSolveStatus, SheafSolverKind,
};
use higher_graphen_core::Id;
use std::collections::BTreeMap;
use std::f64::consts::PI;

fn id(s: &str) -> Id {
    Id::new(s).expect("valid id")
}

fn eye(dim: usize) -> RealMatrix {
    RealMatrix::identity(dim).expect("identity")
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
    let rot = RealMatrix::rotation_2d(2.0 * PI / 3.0).expect("rotation");
    let eye2 = eye(2);
    let f_e1_from =
        RealMatrix::from_row_major(2, 2, rot.data.iter().map(|v| 2.0 * v).collect()).expect("mat");
    let f_e2_from =
        RealMatrix::from_row_major(2, 2, rot.data.iter().map(|v| 0.5 * v).collect()).expect("mat");
    RealCellularSheaf {
        space_id: id("space:rot_consistent"),
        vertex_stalk_dims: BTreeMap::from([(id("u"), 2), (id("v"), 2), (id("w"), 2)]),
        edge_stalk_dims: BTreeMap::from([(id("e1"), 2), (id("e2"), 2), (id("e3"), 2)]),
        restrictions: vec![
            edge("e1", "u", "v", f_e1_from, eye2.clone()),
            edge("e2", "v", "w", f_e2_from, eye2.clone()),
            edge("e3", "w", "u", rot, eye2),
        ],
    }
}

fn frustrated_sign_flip_triangle() -> RealCellularSheaf {
    let one = eye(1);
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
                eye(2),
                RealMatrix::scale(2, -1.0).expect("scale"),
            ),
        ],
    };
    let lap = assemble_sheaf_laplacian(&sheaf).expect("laplacian");
    let n = lap.matrix.rows;
    assert_eq!(n, 5);
    for i in 0..n {
        for j in 0..n {
            let a = lap.matrix.get(i, j).expect("get");
            let b = lap.matrix.get(j, i).expect("get");
            assert!((a - b).abs() < 1e-12);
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
        assert_eq!(rep.status, SheafSolveStatus::Converged);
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
        let lb = rep
            .certified_energy_lower_bound
            .expect("certified lower bound");
        assert!(lb > 1.3 && lb <= rep.dirichlet_energy + 1e-12);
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
fn f1_counterexamples_do_not_emit_false_failed_gluing_obstructions() {
    // Counterexample (A): scalar identity, pin 1e12, init 0, damped 0.9 stops with E=1e4.
    let id_sheaf = RealCellularSheaf {
        space_id: id("space:f1a"),
        vertex_stalk_dims: BTreeMap::from([(id("u"), 1), (id("v"), 1)]),
        edge_stalk_dims: BTreeMap::from([(id("e"), 1)]),
        restrictions: vec![edge("e", "u", "v", eye(1), eye(1))],
    };
    let rep_a = solve_sheaf_diffusion(&SheafDiffusionInput {
        sheaf: id_sheaf,
        initial_assignment: BTreeMap::from([(id("v"), vec![0.0])]),
        dirichlet_pins: BTreeMap::from([(id("u"), vec![1e12])]),
        config: SheafDiffusionConfig {
            solver: SheafSolverKind::DampedDiffusion,
            damping: 0.9,
            tolerance: 1e-10,
            ..SheafDiffusionConfig::default()
        },
    })
    .expect("f1a");
    assert!(rep_a.obstructions.is_empty());
    assert_eq!(rep_a.certified_energy_lower_bound, Some(0.0));

    // Counterexample (B): A = [[1, 1], [0, 1e-12]], b = (0, 1) is satisfiable with rank 2.
    let f_u = RealMatrix::from_row_major(2, 1, vec![0.0, 1.0]).expect("fu");
    let f_v = RealMatrix::from_row_major(2, 2, vec![1.0, 1.0, 0.0, 1e-12]).expect("fv");
    let nearly_dep = RealCellularSheaf {
        space_id: id("space:f1b"),
        vertex_stalk_dims: BTreeMap::from([(id("u"), 1), (id("v"), 2)]),
        edge_stalk_dims: BTreeMap::from([(id("e"), 2)]),
        restrictions: vec![edge("e", "u", "v", f_u, f_v)],
    };
    for solver in [
        SheafSolverKind::DampedDiffusion,
        SheafSolverKind::ConjugateGradient,
    ] {
        let rep_b = solve_sheaf_diffusion(&SheafDiffusionInput {
            sheaf: nearly_dep.clone(),
            initial_assignment: BTreeMap::new(),
            dirichlet_pins: BTreeMap::from([(id("u"), vec![1.0])]),
            config: SheafDiffusionConfig {
                solver,
                ..SheafDiffusionConfig::default()
            },
        })
        .expect("f1b");
        assert!(rep_b.obstructions.is_empty());
    }
}

#[test]
fn h5_and_f2_tiny_restrictions_converge_without_underflow_or_false_obstruction() {
    let h5_sheaf = RealCellularSheaf {
        space_id: id("space:h5"),
        vertex_stalk_dims: BTreeMap::from([(id("u"), 1), (id("v"), 1)]),
        edge_stalk_dims: BTreeMap::from([(id("e"), 1)]),
        restrictions: vec![edge(
            "e",
            "u",
            "v",
            eye(1),
            RealMatrix::scale(1, 1e-12).expect("scale"),
        )],
    };
    for solver in [
        SheafSolverKind::DampedDiffusion,
        SheafSolverKind::ConjugateGradient,
    ] {
        let rep = solve_sheaf_diffusion(&SheafDiffusionInput {
            sheaf: h5_sheaf.clone(),
            initial_assignment: BTreeMap::new(),
            dirichlet_pins: BTreeMap::from([(id("u"), vec![1.0])]),
            config: SheafDiffusionConfig {
                solver,
                ..SheafDiffusionConfig::default()
            },
        })
        .expect("h5");
        assert!(rep.converged);
        assert!(rep.obstructions.is_empty());
        assert!((rep.stalk_values[&id("v")][0] - 1e12).abs() / 1e12 < 1e-9);
    }

    // F2: F = 1e-200, pin u = 1.0, free v = 0.0 must not underflow A^T r to zero before scaling.
    let tiny = RealCellularSheaf {
        space_id: id("space:f2"),
        vertex_stalk_dims: BTreeMap::from([(id("u"), 1), (id("v"), 1)]),
        edge_stalk_dims: BTreeMap::from([(id("e"), 1)]),
        restrictions: vec![edge(
            "e",
            "u",
            "v",
            RealMatrix::scale(1, 1e-200).expect("scale"),
            RealMatrix::scale(1, 1e-200).expect("scale"),
        )],
    };
    for solver in [
        SheafSolverKind::DampedDiffusion,
        SheafSolverKind::ConjugateGradient,
    ] {
        let rep = solve_sheaf_diffusion(&SheafDiffusionInput {
            sheaf: tiny.clone(),
            initial_assignment: BTreeMap::new(),
            dirichlet_pins: BTreeMap::from([(id("u"), vec![1.0])]),
            config: SheafDiffusionConfig {
                solver,
                ..SheafDiffusionConfig::default()
            },
        })
        .expect("f2");
        assert_eq!(rep.status, SheafSolveStatus::Converged);
        assert!(rep.obstructions.is_empty());
        assert!((rep.stalk_values[&id("v")][0] - 1.0).abs() < 1e-9);
    }
}

#[test]
fn f11_status_matches_recomputed_true_residual_and_m6_rescaling_invariant() {
    let id_sheaf = RealCellularSheaf {
        space_id: id("space:f11"),
        vertex_stalk_dims: BTreeMap::from([(id("u"), 1), (id("v"), 1)]),
        edge_stalk_dims: BTreeMap::from([(id("e"), 1)]),
        restrictions: vec![edge("e", "u", "v", eye(1), eye(1))],
    };
    let rep = solve_sheaf_diffusion(&SheafDiffusionInput {
        sheaf: id_sheaf,
        initial_assignment: BTreeMap::from([(id("v"), vec![1e16])]),
        dirichlet_pins: BTreeMap::from([(id("u"), vec![1.0])]),
        config: SheafDiffusionConfig {
            solver: SheafSolverKind::ConjugateGradient,
            tolerance: 0.0,
            max_iterations: 5,
            ..SheafDiffusionConfig::default()
        },
    })
    .expect("f11");
    assert_eq!(rep.converged, rep.relative_residual_norm <= 0.0);
    assert_eq!(
        rep.status == SheafSolveStatus::Converged,
        rep.relative_residual_norm <= 0.0
    );

    let base = frustrated_sign_flip_triangle();
    let rep_small = solve_sheaf_diffusion(&SheafDiffusionInput {
        sheaf: base.clone(),
        initial_assignment: BTreeMap::new(),
        dirichlet_pins: BTreeMap::from([(id("u"), vec![1e-6])]),
        config: SheafDiffusionConfig {
            solver: SheafSolverKind::DampedDiffusion,
            obstruction_eps: 1e-18,
            ..SheafDiffusionConfig::default()
        },
    })
    .expect("small");
    let rep_large = solve_sheaf_diffusion(&SheafDiffusionInput {
        sheaf: base,
        initial_assignment: BTreeMap::new(),
        dirichlet_pins: BTreeMap::from([(id("u"), vec![1e6])]),
        config: SheafDiffusionConfig {
            solver: SheafSolverKind::DampedDiffusion,
            obstruction_eps: 1e6,
            ..SheafDiffusionConfig::default()
        },
    })
    .expect("large");
    assert_eq!(rep_small.iterations_used, rep_large.iterations_used);
    assert!((rep_small.relative_residual_norm - rep_large.relative_residual_norm).abs() < 1e-12);
}

#[test]
fn m5_overflowing_pinned_energy_and_truncated_or_loose_runs_behave_safely() {
    let huge = RealCellularSheaf {
        space_id: id("space:huge"),
        vertex_stalk_dims: BTreeMap::from([(id("u"), 1), (id("v"), 1)]),
        edge_stalk_dims: BTreeMap::from([(id("e"), 1)]),
        restrictions: vec![edge("e", "u", "v", eye(1), eye(1))],
    };
    assert!(solve_sheaf_diffusion(&SheafDiffusionInput {
        sheaf: huge,
        initial_assignment: BTreeMap::new(),
        dirichlet_pins: BTreeMap::from([(id("u"), vec![1e200]), (id("v"), vec![0.0])]),
        config: SheafDiffusionConfig::default(),
    })
    .is_err());

    let frust = frustrated_sign_flip_triangle();
    let truncated = solve_sheaf_diffusion(&SheafDiffusionInput {
        sheaf: frust.clone(),
        initial_assignment: BTreeMap::new(),
        dirichlet_pins: BTreeMap::from([(id("u"), vec![1.0])]),
        config: SheafDiffusionConfig {
            solver: SheafSolverKind::DampedDiffusion,
            max_iterations: 0,
            ..SheafDiffusionConfig::default()
        },
    })
    .expect("truncated");
    assert_eq!(truncated.status, SheafSolveStatus::MaxIterationsReached);
    assert!(!truncated.converged);
    assert!(truncated.obstructions.is_empty());

    let loose = solve_sheaf_diffusion(&SheafDiffusionInput {
        sheaf: frust,
        initial_assignment: BTreeMap::new(),
        dirichlet_pins: BTreeMap::from([(id("u"), vec![1.0])]),
        config: SheafDiffusionConfig {
            solver: SheafSolverKind::DampedDiffusion,
            tolerance: 0.5,
            ..SheafDiffusionConfig::default()
        },
    })
    .expect("loose");
    assert!(loose.converged);
    // Certified QR lower bound is exact even with loose tolerance; it proves E_min ≈ 4/3 > 1e-6.
    assert!(loose.certified_energy_lower_bound.expect("lb") > 1.3);
}

#[test]
fn incompatible_rotation_cycle_and_localized_line_disagreements() {
    let rot_half_pi = RealMatrix::rotation_2d(PI / 2.0).expect("rot");
    let eye2 = eye(2);
    let rot_sheaf = RealCellularSheaf {
        space_id: id("space:rot_frust"),
        vertex_stalk_dims: BTreeMap::from([(id("u"), 2), (id("v"), 2), (id("w"), 2)]),
        edge_stalk_dims: BTreeMap::from([(id("e1"), 2), (id("e2"), 2), (id("e3"), 2)]),
        restrictions: vec![
            edge("e1", "u", "v", eye2.clone(), eye2.clone()),
            edge("e2", "v", "w", eye2.clone(), eye2.clone()),
            edge("e3", "w", "u", rot_half_pi, eye2),
        ],
    };
    let rep = solve_sheaf_diffusion(&SheafDiffusionInput {
        sheaf: rot_sheaf,
        initial_assignment: BTreeMap::new(),
        dirichlet_pins: BTreeMap::from([(id("u"), vec![1.0, 0.0])]),
        config: SheafDiffusionConfig::default(),
    })
    .expect("solve");
    assert!(rep.converged);
    assert!((rep.dirichlet_energy - 2.0 / 3.0).abs() < 1e-8);
    assert_eq!(rep.obstructions.len(), 1);

    let one = eye(1);
    let line = RealCellularSheaf {
        space_id: id("space:line"),
        vertex_stalk_dims: BTreeMap::from([(id("a"), 1), (id("b"), 1), (id("c"), 1), (id("d"), 1)]),
        edge_stalk_dims: BTreeMap::from([(id("ab"), 1), (id("bc"), 1), (id("cd"), 1)]),
        restrictions: vec![
            edge("cd", "c", "d", one.clone(), one.clone()),
            edge("bc", "b", "c", one.clone(), one.clone()),
            edge("ab", "a", "b", one.clone(), one),
        ],
    };
    let line_rep = solve_sheaf_diffusion(&SheafDiffusionInput {
        sheaf: line,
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
    assert_eq!(line_rep.iterations_used, 0);
    assert_eq!(line_rep.edge_disagreements[0].edge_id, id("bc"));
    assert_eq!(line_rep.obstructions[0].location_cell_ids, vec![id("bc")]);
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

    let loop_sheaf = RealCellularSheaf {
        space_id: id("space:loop"),
        vertex_stalk_dims: BTreeMap::from([(id("u"), 2)]),
        edge_stalk_dims: BTreeMap::from([(id("e"), 2)]),
        restrictions: vec![edge(
            "e",
            "u",
            "u",
            eye(2),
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
fn h6_and_f3_byte_budget_and_validated_deserialization() {
    assert!(RealMatrix::identity(usize::MAX).is_err());
    assert!(RealMatrix::identity(1usize << 31).is_err());
    assert!(RealMatrix::scale(usize::MAX, 2.0).is_err());
    assert!(RealMatrix::from_row_major(2, 2, vec![1.0, 2.0]).is_err());
    assert!(RealMatrix::from_row_major(1, 1, vec![f64::NAN]).is_err());
    assert!(RealMatrix::projection(2, &[2]).is_err());

    let huge_rows_json = format!(r#"{{"rows":{},"cols":0,"data":[]}}"#, u64::MAX);
    assert!(serde_json::from_str::<RealMatrix>(&huge_rows_json).is_err());
    let huge_rows_mat = RealMatrix {
        rows: usize::MAX,
        cols: 0,
        data: Vec::new(),
    };
    assert!(huge_rows_mat.apply(&[]).is_err());

    let bad_json = r#"{"rows":1,"cols":1,"data":[]}"#;
    assert!(serde_json::from_str::<RealMatrix>(bad_json).is_err());

    let huge_dim_sheaf = RealCellularSheaf {
        space_id: id("space:huge_dim"),
        vertex_stalk_dims: BTreeMap::from([(id("u"), usize::MAX)]),
        edge_stalk_dims: BTreeMap::new(),
        restrictions: Vec::new(),
    };
    assert!(solve_sheaf_diffusion(&SheafDiffusionInput {
        sheaf: huge_dim_sheaf,
        initial_assignment: BTreeMap::new(),
        dirichlet_pins: BTreeMap::new(),
        config: SheafDiffusionConfig::default(),
    })
    .is_err());

    let overflow_layout = RealCellularSheaf {
        space_id: id("space:ovf"),
        vertex_stalk_dims: BTreeMap::from([(id("u"), usize::MAX), (id("v"), 1)]),
        edge_stalk_dims: BTreeMap::new(),
        restrictions: Vec::new(),
    };
    assert!(assemble_sheaf_laplacian(&overflow_layout).is_err());
}

#[test]
fn validation_rejects_bad_shapes_duplicates_unknown_vertices_and_params() {
    let bad_shape = RealCellularSheaf {
        space_id: id("space:bad"),
        vertex_stalk_dims: BTreeMap::from([(id("u"), 2), (id("v"), 1)]),
        edge_stalk_dims: BTreeMap::from([(id("e"), 1)]),
        restrictions: vec![edge("e", "u", "v", eye(1), eye(1))],
    };
    assert!(assemble_sheaf_laplacian(&bad_shape).is_err());

    let one = eye(1);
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
    assert!(solve_sheaf_diffusion(&SheafDiffusionInput {
        sheaf: valid.clone(),
        initial_assignment: BTreeMap::from([(id("missing"), vec![1.0])]),
        dirichlet_pins: BTreeMap::new(),
        config: SheafDiffusionConfig::default(),
    })
    .is_err());
    assert!(solve_sheaf_diffusion(&SheafDiffusionInput {
        sheaf: valid.clone(),
        initial_assignment: BTreeMap::new(),
        dirichlet_pins: BTreeMap::from([(id("u"), vec![1.0, 2.0])]),
        config: SheafDiffusionConfig::default(),
    })
    .is_err());
    assert!(solve_sheaf_diffusion(&SheafDiffusionInput {
        sheaf: valid.clone(),
        initial_assignment: BTreeMap::new(),
        dirichlet_pins: BTreeMap::new(),
        config: SheafDiffusionConfig {
            damping: 1.5,
            ..SheafDiffusionConfig::default()
        },
    })
    .is_err());
    assert!(solve_sheaf_diffusion(&SheafDiffusionInput {
        sheaf: valid,
        initial_assignment: BTreeMap::new(),
        dirichlet_pins: BTreeMap::new(),
        config: SheafDiffusionConfig {
            solver: SheafSolverKind::DampedDiffusion,
            step_size: Some(0.0),
            ..SheafDiffusionConfig::default()
        },
    })
    .is_err());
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
    let input_rt: SheafDiffusionInput =
        serde_json::from_str(&serde_json::to_string(&input_a).expect("ser")).expect("de");
    assert_eq!(input_a, input_rt);
    let rep_rt: SheafDiffusionReport =
        serde_json::from_str(&serde_json::to_string(&rep_a).expect("ser")).expect("de");
    assert_eq!(rep_a.stalk_values, rep_rt.stalk_values);
    assert_eq!(rep_a.solver, rep_rt.solver);
    assert_eq!(rep_a.converged, rep_rt.converged);
    assert_eq!(rep_a.status, rep_rt.status);
    assert_eq!(rep_a.iterations_used, rep_rt.iterations_used);
    assert_eq!(rep_a.has_pins, rep_rt.has_pins);
    assert_eq!(rep_a.effective_step_size, rep_rt.effective_step_size);
    assert_eq!(rep_a.obstructions, rep_rt.obstructions);
    assert!((rep_a.dirichlet_energy - rep_rt.dirichlet_energy).abs() < 1e-15);
    assert!((rep_a.residual_norm - rep_rt.residual_norm).abs() < 1e-15);
    assert!((rep_a.relative_residual_norm - rep_rt.relative_residual_norm).abs() < 1e-15);
    assert_edge_witnesses_close(&rep_a, &rep_rt);
    let unknown_cfg = serde_json::from_str::<SheafDiffusionConfig>(
        r#"{"solver":"conjugate_gradient","extra":true}"#,
    );
    assert!(unknown_cfg.is_err());
}

fn assert_edge_witnesses_close(a: &SheafDiffusionReport, b: &SheafDiffusionReport) {
    assert_eq!(a.edge_disagreements.len(), b.edge_disagreements.len());
    for (wa, wb) in a.edge_disagreements.iter().zip(b.edge_disagreements.iter()) {
        assert_eq!(wa.edge_id, wb.edge_id);
        assert_eq!(wa.from_vertex, wb.from_vertex);
        assert_eq!(wa.to_vertex, wb.to_vertex);
        assert!((wa.norm - wb.norm).abs() < 1e-15);
        assert!((wa.squared_norm - wb.squared_norm).abs() < 1e-15);
    }
}
