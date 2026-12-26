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

fn edge(eid: &str, u: &str, v: &str, fu: RealMatrix, fv: RealMatrix) -> RealEdgeRestriction {
    let (edge_id, from_vertex, to_vertex) = (id(eid), id(u), id(v));
    RealEdgeRestriction {
        edge_id,
        from_vertex,
        to_vertex,
        from_matrix: fu,
        to_matrix: fv,
    }
}

fn assert_vec_close(actual: &[f64], expected: &[f64], tol: f64) {
    assert_eq!(actual.len(), expected.len());
    for (a, e) in actual.iter().zip(expected.iter()) {
        assert!((a - e).abs() < tol, "expected {e}, got {a}");
    }
}

fn scale(dim: usize, f: f64) -> RealMatrix {
    RealMatrix::scale(dim, f).expect("scale")
}

fn scalar_sheaf(space: &str, fu: f64, fv: f64) -> RealCellularSheaf {
    sheaf_of(
        space,
        &[("u", 1), ("v", 1)],
        &[("e", 1)],
        vec![edge("e", "u", "v", scale(1, fu), scale(1, fv))],
    )
}

fn mk_input(
    sheaf: RealCellularSheaf,
    initial_assignment: Map,
    dirichlet_pins: Map,
    config: SheafDiffusionConfig,
) -> SheafDiffusionInput {
    SheafDiffusionInput {
        sheaf,
        initial_assignment,
        dirichlet_pins,
        config,
    }
}

type Map = BTreeMap<Id, Vec<f64>>;

const BOTH: [SheafSolverKind; 2] = [
    SheafSolverKind::DampedDiffusion,
    SheafSolverKind::ConjugateGradient,
];

fn solve_cfg(
    sheaf: RealCellularSheaf,
    init: Map,
    pins: Map,
    cfg: SheafDiffusionConfig,
) -> SheafDiffusionReport {
    solve_sheaf_diffusion(&mk_input(sheaf, init, pins, cfg)).expect("solve")
}

fn solve_err(sheaf: RealCellularSheaf, init: Map, pins: Map, cfg: SheafDiffusionConfig) {
    assert!(solve_sheaf_diffusion(&mk_input(sheaf, init, pins, cfg)).is_err());
}

fn pin(v: &str, vals: &[f64]) -> Map {
    BTreeMap::from([(id(v), vals.to_vec())])
}

fn mat(rows: usize, cols: usize, data: Vec<f64>) -> RealMatrix {
    RealMatrix::from_row_major(rows, cols, data).expect("mat")
}

fn def() -> SheafDiffusionConfig {
    SheafDiffusionConfig::default()
}

fn def_cfg(solver: SheafSolverKind) -> SheafDiffusionConfig {
    SheafDiffusionConfig { solver, ..def() }
}

fn sheaf_of(
    space: &str,
    vs: &[(&str, usize)],
    es: &[(&str, usize)],
    restrictions: Vec<RealEdgeRestriction>,
) -> RealCellularSheaf {
    RealCellularSheaf {
        space_id: id(space),
        vertex_stalk_dims: vs.iter().map(|&(k, d)| (id(k), d)).collect(),
        edge_stalk_dims: es.iter().map(|&(k, d)| (id(k), d)).collect(),
        restrictions,
    }
}

fn consistent_rotation_scaling_sheaf() -> RealCellularSheaf {
    let rot = RealMatrix::rotation_2d(2.0 * PI / 3.0).expect("rotation");
    let eye2 = eye(2);
    let f_e1_from = mat(2, 2, rot.data.iter().map(|v| 2.0 * v).collect());
    let f_e2_from = mat(2, 2, rot.data.iter().map(|v| 0.5 * v).collect());
    sheaf_of(
        "space:rot_consistent",
        &[("u", 2), ("v", 2), ("w", 2)],
        &[("e1", 2), ("e2", 2), ("e3", 2)],
        vec![
            edge("e1", "u", "v", f_e1_from, eye2.clone()),
            edge("e2", "v", "w", f_e2_from, eye2.clone()),
            edge("e3", "w", "u", rot, eye2),
        ],
    )
}

fn frustrated_sign_flip_triangle() -> RealCellularSheaf {
    let one = eye(1);
    let neg = RealMatrix::scale(1, -1.0).expect("neg");
    sheaf_of(
        "space:sign_flip",
        &[("u", 1), ("v", 1), ("w", 1)],
        &[("e1", 1), ("e2", 1), ("e3", 1)],
        vec![
            edge("e1", "u", "v", one.clone(), one.clone()),
            edge("e2", "v", "w", one.clone(), one.clone()),
            edge("e3", "w", "u", one, neg),
        ],
    )
}

#[test]
fn laplacian_is_symmetric_and_matches_dirichlet_energy() {
    let sheaf = sheaf_of(
        "space:lap",
        &[("a", 2), ("b", 3)],
        &[("e1", 2), ("loop", 2)],
        vec![
            edge(
                "e1",
                "a",
                "b",
                RealMatrix::rotation_2d(0.7).expect("rot"),
                RealMatrix::projection(3, &[0, 2]).expect("proj"),
            ),
            edge("loop", "a", "a", eye(2), scale(2, -1.0)),
        ],
    );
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
    for solver in BOTH {
        let cfg = SheafDiffusionConfig {
            solver,
            max_iterations: 5000,
            tolerance: 1e-10,
            ..SheafDiffusionConfig::default()
        };
        let rep = solve_cfg(sheaf.clone(), Map::new(), pin("u", &[1.0, 0.0]), cfg);
        assert!(rep.converged && rep.status == SheafSolveStatus::Converged);
        assert!(rep.dirichlet_energy < 1e-10 && rep.obstructions.is_empty());
        assert_vec_close(&rep.stalk_values[&id("u")], &[1.0, 0.0], 1e-12);
        let s3 = 3.0_f64.sqrt();
        assert_vec_close(&rep.stalk_values[&id("v")], &[-1.0, s3], 1e-8);
        assert_vec_close(&rep.stalk_values[&id("w")], &[-0.5, -0.5 * s3], 1e-8);
    }
}

#[test]
fn projection_harmonic_extension_preserves_uncoupled_coordinate() {
    let p = RealMatrix::projection(2, &[0]).expect("proj");
    let sheaf = sheaf_of(
        "space:proj",
        &[("u", 2), ("v", 2)],
        &[("e1", 1)],
        vec![edge("e1", "u", "v", p.clone(), p)],
    );
    let rep = solve_cfg(
        sheaf,
        pin("v", &[99.0, 7.25]),
        pin("u", &[3.0, -5.0]),
        SheafDiffusionConfig::default(),
    );
    assert!(rep.converged && rep.dirichlet_energy < 1e-12);
    assert_vec_close(&rep.stalk_values[&id("v")], &[3.0, 7.25], 1e-10);
}

#[test]
fn frustrated_sign_flip_triangle_matches_exact_harmonic_energy_and_emits_obstruction() {
    let sheaf = frustrated_sign_flip_triangle();
    for solver in BOTH {
        let cfg = SheafDiffusionConfig {
            solver,
            max_iterations: 2000,
            tolerance: 1e-10,
            obstruction_eps: 1e-6,
            ..SheafDiffusionConfig::default()
        };
        let rep = solve_cfg(sheaf.clone(), Map::new(), pin("u", &[1.0]), cfg);
        assert!(rep.converged && (rep.dirichlet_energy - 4.0 / 3.0).abs() < 1e-9);
        let lb = rep.certified_energy_lower_bound.expect("lb");
        assert!(lb > 1.3 && lb <= rep.dirichlet_energy + 1e-12);
        assert_vec_close(&rep.stalk_values[&id("u")], &[1.0], 1e-12);
        assert_vec_close(&rep.stalk_values[&id("v")], &[1.0 / 3.0], 1e-8);
        assert_vec_close(&rep.stalk_values[&id("w")], &[-1.0 / 3.0], 1e-8);
        assert_eq!(rep.edge_disagreements.len(), 3);
        assert!(rep
            .edge_disagreements
            .iter()
            .all(|w| (w.norm - 2.0 / 3.0).abs() < 1e-8));
        assert_eq!(rep.obstructions.len(), 1);
        let o = &rep.obstructions[0];
        assert_eq!(o.obstruction_type, ObstructionType::FailedGluing);
        assert_eq!(o.location_cell_ids.len(), 3);
    }
}

#[test]
fn r4_01_all_pinned_energy_accumulation_and_r4_06_zero_dim_edge() {
    let eps = f64::EPSILON;
    let small = 3.0 * 2.0_f64.powi(-28);
    for large_pos in [0usize, 32, 64] {
        let (mut vs, mut es, mut rs) =
            (BTreeMap::from([(id("u"), 1)]), BTreeMap::new(), Vec::new());
        let mut pins = pin("u", &[1.0]);
        for i in 0..65 {
            let (eid, wid) = (format!("e{i:02}"), format!("w{i:02}"));
            let r = if i == large_pos { 1.0 } else { small };
            vs.insert(id(&wid), 1);
            es.insert(id(&eid), 1);
            pins.insert(id(&wid), vec![0.0]);
            rs.push(edge(&eid, "u", &wid, scale(1, r), eye(1)));
        }
        let sheaf = RealCellularSheaf {
            space_id: id("space:r4_01"),
            vertex_stalk_dims: vs,
            edge_stalk_dims: es,
            restrictions: rs,
        };
        let cfg = SheafDiffusionConfig {
            obstruction_eps: 1.0 + 48.0 * eps,
            ..SheafDiffusionConfig::default()
        };
        let rep = solve_cfg(sheaf, Map::new(), pins, cfg);
        assert!(rep.obstructions.is_empty());
        assert!(rep.certified_energy_lower_bound.unwrap_or(0.0) <= 1.0 + 36.0 * eps);
        assert!(large_pos == 64 || rep.certified_energy_lower_bound.is_some());
    }
    let r = edge("e", "a", "b", mat(1, 0, vec![]), eye(1));
    let s = sheaf_of("space:r4_06", &[("a", 0), ("b", 1)], &[("e", 1)], vec![r]);
    let lap = assemble_sheaf_laplacian(&s).expect("lap").matrix;
    assert!((lap.get(0, 0).expect("g") - 1.0).abs() < 1e-12);
}

#[test]
fn f1_counterexamples_do_not_emit_false_failed_gluing_obstructions() {
    let cfg = SheafDiffusionConfig {
        solver: SheafSolverKind::DampedDiffusion,
        damping: 0.9,
        tolerance: 1e-10,
        ..SheafDiffusionConfig::default()
    };
    let rep_a = solve_cfg(
        scalar_sheaf("space:f1a", 1.0, 1.0),
        pin("v", &[0.0]),
        pin("u", &[1e12]),
        cfg,
    );
    assert!(rep_a.obstructions.is_empty());
    assert_eq!(rep_a.certified_energy_lower_bound, Some(0.0));

    let e = edge(
        "e",
        "u",
        "v",
        mat(2, 1, vec![0.0, 1.0]),
        mat(2, 2, vec![1.0, 1.0, 0.0, 1e-12]),
    );
    let nearly_dep = sheaf_of("space:f1b", &[("u", 1), ("v", 2)], &[("e", 2)], vec![e]);
    for solver in BOTH {
        let rep_b = solve_cfg(
            nearly_dep.clone(),
            BTreeMap::new(),
            pin("u", &[1.0]),
            def_cfg(solver),
        );
        assert!(rep_b.obstructions.is_empty());
        assert!(matches!(
            rep_b.certified_energy_lower_bound,
            None | Some(0.0)
        ));
    }
}

#[test]
fn g1_rank_deficient_qr_withholds_certificate_and_obstruction() {
    let cases = [
        (vec![1.0, 1.0, 1.0, 1.0 - f64::EPSILON], true),
        (vec![1.0, 1.0, 1.0 - f64::EPSILON, 1.0], true),
        (vec![1.0, 1.0, 1.0, 1.0 - 2.0 * f64::EPSILON], false),
    ];
    for (data, must_be_none) in cases {
        let sheaf = sheaf_of(
            "space:g1",
            &[("u", 1), ("v", 2)],
            &[("e", 2)],
            vec![edge(
                "e",
                "u",
                "v",
                mat(2, 1, vec![1.0, -1.0]),
                mat(2, 2, data),
            )],
        );
        for solver in [
            SheafSolverKind::DampedDiffusion,
            SheafSolverKind::ConjugateGradient,
        ] {
            let rep = solve_cfg(
                sheaf.clone(),
                pin("v", &[0.0, 0.0]),
                pin("u", &[1.0]),
                def_cfg(solver),
            );
            let ok = if must_be_none {
                rep.certified_energy_lower_bound.is_none()
            } else {
                matches!(rep.certified_energy_lower_bound, None | Some(0.0))
            };
            assert!(
                ok,
                "unexpected lower bound {:?}",
                rep.certified_energy_lower_bound
            );
            assert!(rep.obstructions.is_empty());
        }
    }
}

#[test]
fn g2_residual_formation_cancellation_emits_no_false_obstruction() {
    let f_u = mat(1, 3, vec![1e16, 1.0, -1e16]);
    let pins = BTreeMap::from([(id("u"), vec![1.0, 1.0, 1.0]), (id("v"), vec![1.0])]);
    let sheaf_m0 = sheaf_of(
        "space:g2_m0",
        &[("u", 3), ("v", 1)],
        &[("e", 1)],
        vec![edge("e", "u", "v", f_u.clone(), eye(1))],
    );
    let rep_m0 = solve_cfg(
        sheaf_m0,
        BTreeMap::new(),
        pins.clone(),
        SheafDiffusionConfig::default(),
    );
    assert_eq!(rep_m0.certified_energy_lower_bound, Some(0.0));
    assert!(rep_m0.obstructions.is_empty());

    let sheaf_qr = sheaf_of(
        "space:g2_qr",
        &[("u", 3), ("v", 1), ("w", 1)],
        &[("e", 1), ("e1", 1), ("e2", 1)],
        vec![
            edge("e", "u", "v", f_u, eye(1)),
            edge("e1", "v", "w", eye(1), eye(1)),
            edge(
                "e2",
                "w",
                "v",
                eye(1),
                RealMatrix::scale(1, 2.0).expect("s"),
            ),
        ],
    );
    let rep_qr = solve_cfg(
        sheaf_qr,
        BTreeMap::new(),
        pins,
        SheafDiffusionConfig::default(),
    );
    assert_eq!(rep_qr.certified_energy_lower_bound, Some(0.0));
    assert!(rep_qr.obstructions.is_empty());
}

#[test]
fn h5_and_f2_tiny_restrictions_converge_without_underflow_or_false_obstruction() {
    let h5 = scalar_sheaf("space:h5", 1.0, 1e-12);
    let tiny = scalar_sheaf("space:f2", 1e-200, 1e-200);
    for s in BOTH {
        let r = solve_cfg(h5.clone(), Map::new(), pin("u", &[1.0]), def_cfg(s));
        assert!(r.converged && r.obstructions.is_empty() && r.dirichlet_energy < 1e-18);
        assert!((r.stalk_values[&id("v")][0] - 1e12).abs() / 1e12 < 1e-9);
        let r2 = solve_cfg(tiny.clone(), Map::new(), pin("u", &[1.0]), def_cfg(s));
        assert_eq!(r2.status, SheafSolveStatus::Converged);
        assert!(r2.obstructions.is_empty() && (r2.stalk_values[&id("v")][0] - 1.0).abs() < 1e-9);
    }
}

#[test]
fn f11_status_matches_recomputed_true_residual_and_m6_rescaling_invariant() {
    let cfg = SheafDiffusionConfig {
        solver: SheafSolverKind::ConjugateGradient,
        tolerance: 0.0,
        max_iterations: 5,
        ..def()
    };
    let s1 = scalar_sheaf("space:f11", 1.0, 1.0);
    let rep = solve_cfg(s1, pin("v", &[1e16]), pin("u", &[1.0]), cfg);
    assert!(rep.converged && rep.status == SheafSolveStatus::Converged);
    assert_eq!(rep.relative_residual_norm, 0.0);
    assert!((rep.stalk_values[&id("v")][0] - 1.0).abs() < 1e-12 && rep.iterations_used >= 2);

    let s2 = scalar_sheaf("space:m6", 1e-16, 1e-16);
    let m6 = solve_cfg(s2, Map::new(), pin("u", &[1e8]), def());
    assert_eq!(
        (m6.status, m6.iterations_used),
        (SheafSolveStatus::Converged, 1)
    );
    assert!(m6.obstructions.is_empty() && (m6.stalk_values[&id("v")][0] - 1e8).abs() / 1e8 < 1e-12);

    let base = frustrated_sign_flip_triangle();
    let dd = def_cfg(SheafSolverKind::DampedDiffusion);
    let cs = SheafDiffusionConfig {
        obstruction_eps: 1e-18,
        ..dd.clone()
    };
    let cl = SheafDiffusionConfig {
        obstruction_eps: 1e6,
        ..dd
    };
    let rs = solve_cfg(base.clone(), Map::new(), pin("u", &[1e-6]), cs);
    let rl = solve_cfg(base, Map::new(), pin("u", &[1e6]), cl);
    assert_eq!(rs.iterations_used, rl.iterations_used);
    assert!((rs.relative_residual_norm - rl.relative_residual_norm).abs() < 1e-12);
}

#[test]
fn m5_overflowing_pinned_energy_and_truncated_or_loose_runs_behave_safely() {
    let huge = BTreeMap::from([(id("u"), vec![1e200]), (id("v"), vec![0.0])]);
    solve_err(
        scalar_sheaf("space:huge", 1.0, 1.0),
        Map::new(),
        huge,
        def(),
    );

    let frust = frustrated_sign_flip_triangle();
    let dd = def_cfg(SheafSolverKind::DampedDiffusion);
    let c0 = SheafDiffusionConfig {
        max_iterations: 0,
        ..dd.clone()
    };
    let truncated = solve_cfg(frust.clone(), Map::new(), pin("u", &[1.0]), c0);
    assert_eq!(truncated.status, SheafSolveStatus::MaxIterationsReached);
    assert!(!truncated.converged && truncated.obstructions.is_empty());

    let cl = SheafDiffusionConfig {
        tolerance: 0.5,
        ..dd
    };
    let loose = solve_cfg(frust, Map::new(), pin("u", &[1.0]), cl);
    assert!(loose.converged);
    // Conservative QR lower bound accounts for rounding error even with loose tolerance.
    assert!(loose.certified_energy_lower_bound.expect("lb") > 1.3);
    let o = &loose.obstructions;
    assert!(o.len() == 1 && o[0].obstruction_type == ObstructionType::FailedGluing);
}

#[test]
fn incompatible_rotation_cycle_and_localized_line_disagreements() {
    let rot_half_pi = RealMatrix::rotation_2d(PI / 2.0).expect("rot");
    let eye2 = eye(2);
    let rot_sheaf = sheaf_of(
        "space:rot_frust",
        &[("u", 2), ("v", 2), ("w", 2)],
        &[("e1", 2), ("e2", 2), ("e3", 2)],
        vec![
            edge("e1", "u", "v", eye2.clone(), eye2.clone()),
            edge("e2", "v", "w", eye2.clone(), eye2.clone()),
            edge("e3", "w", "u", rot_half_pi, eye2),
        ],
    );
    let rep = solve_cfg(
        rot_sheaf,
        BTreeMap::new(),
        pin("u", &[1.0, 0.0]),
        SheafDiffusionConfig::default(),
    );
    assert!(rep.converged && (rep.dirichlet_energy - 2.0 / 3.0).abs() < 1e-8);
    assert_eq!(rep.obstructions.len(), 1);

    let one = eye(1);
    let line = sheaf_of(
        "space:line",
        &[("a", 1), ("b", 1), ("c", 1), ("d", 1)],
        &[("ab", 1), ("bc", 1), ("cd", 1)],
        vec![
            edge("cd", "c", "d", one.clone(), one.clone()),
            edge("bc", "b", "c", one.clone(), one.clone()),
            edge("ab", "a", "b", one.clone(), one),
        ],
    );
    let line_pins = BTreeMap::from([
        (id("a"), vec![0.0]),
        (id("b"), vec![0.0]),
        (id("c"), vec![1.0]),
        (id("d"), vec![1.0]),
    ]);
    let line_rep = solve_cfg(
        line,
        BTreeMap::new(),
        line_pins,
        SheafDiffusionConfig::default(),
    );
    assert_eq!(line_rep.iterations_used, 0);
    assert_eq!(line_rep.edge_disagreements[0].edge_id, id("bc"));
    assert_eq!(line_rep.obstructions[0].location_cell_ids, vec![id("bc")]);
}

#[test]
fn self_loop_and_empty_sheaf_behave_cleanly() {
    let empty = solve_cfg(
        sheaf_of("space:empty", &[], &[], Vec::new()),
        BTreeMap::new(),
        BTreeMap::new(),
        SheafDiffusionConfig::default(),
    );
    assert!(empty.converged && empty.dirichlet_energy == 0.0);

    let loop_sheaf = sheaf_of(
        "space:loop",
        &[("u", 2)],
        &[("e", 2)],
        vec![edge("e", "u", "u", eye(2), scale(2, -1.0))],
    );
    let unpinned = solve_cfg(
        loop_sheaf.clone(),
        pin("u", &[1.0, -2.0]),
        BTreeMap::new(),
        def_cfg(SheafSolverKind::DampedDiffusion),
    );
    assert!(unpinned.converged && unpinned.obstructions.is_empty());
    assert_vec_close(&unpinned.stalk_values[&id("u")], &[0.0, 0.0], 1e-9);

    let pinned = solve_cfg(
        loop_sheaf,
        BTreeMap::new(),
        pin("u", &[1.0, 0.0]),
        SheafDiffusionConfig::default(),
    );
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
    assert!(RealMatrix::projection(usize::MAX, &[]).is_err());
    assert!(RealMatrix::projection(1usize << 31, &[]).is_err());

    let zero_col = mat(150, 0, Vec::new());
    let over_rows = sheaf_of(
        "space:g5_rows",
        &[("u", 1), ("v", 1), ("z", 0)],
        &[("e1", 1), ("e2", 1), ("z1", 150), ("z2", 150)],
        vec![
            edge("e1", "u", "v", eye(1), eye(1)),
            edge("e2", "v", "u", eye(1), scale(1, -1.0)),
            edge("z1", "z", "z", zero_col.clone(), zero_col.clone()),
            edge("z2", "z", "z", zero_col.clone(), zero_col),
        ],
    );
    let g5_rep = solve_cfg(
        over_rows,
        Map::new(),
        pin("u", &[1.0]),
        SheafDiffusionConfig::default(),
    );
    assert!(g5_rep.certified_energy_lower_bound.is_none() && g5_rep.obstructions.is_empty());

    let huge_rows_json = format!(r#"{{"rows":{},"cols":0,"data":[]}}"#, u64::MAX);
    assert!(serde_json::from_str::<RealMatrix>(&huge_rows_json).is_err());
    assert!(RealMatrix {
        rows: usize::MAX,
        cols: 0,
        data: Vec::new()
    }
    .apply(&[])
    .is_err());
    assert!(serde_json::from_str::<RealMatrix>(r#"{"rows":1,"cols":1,"data":[]}"#).is_err());

    let huge_dim = sheaf_of("space:huge_dim", &[("u", usize::MAX)], &[], Vec::new());
    solve_err(
        huge_dim,
        Map::new(),
        Map::new(),
        SheafDiffusionConfig::default(),
    );

    let ovf = sheaf_of("space:ovf", &[("u", usize::MAX), ("v", 1)], &[], Vec::new());
    assert!(assemble_sheaf_laplacian(&ovf).is_err());
}

#[test]
fn validation_rejects_bad_shapes_duplicates_unknown_vertices_and_params() {
    let bad_shape = sheaf_of(
        "space:bad",
        &[("u", 2), ("v", 1)],
        &[("e", 1)],
        vec![edge("e", "u", "v", eye(1), eye(1))],
    );
    assert!(assemble_sheaf_laplacian(&bad_shape).is_err());

    let one = eye(1);
    let dup = sheaf_of(
        "space:dup",
        &[("u", 1), ("v", 1)],
        &[("e", 1)],
        vec![
            edge("e", "u", "v", one.clone(), one.clone()),
            edge("e", "u", "v", one.clone(), one),
        ],
    );
    assert!(assemble_sheaf_laplacian(&dup).is_err());

    let v = frustrated_sign_flip_triangle();
    let (e, d) = (Map::new(), SheafDiffusionConfig::default());
    let bad_damp = SheafDiffusionConfig {
        damping: 1.5,
        ..d.clone()
    };
    let bad_step = SheafDiffusionConfig {
        solver: SheafSolverKind::DampedDiffusion,
        step_size: Some(0.0),
        ..d.clone()
    };
    solve_err(v.clone(), pin("missing", &[1.0]), e.clone(), d.clone());
    solve_err(v.clone(), e.clone(), pin("u", &[1.0, 2.0]), d);
    solve_err(v.clone(), e.clone(), e.clone(), bad_damp);
    solve_err(v, e.clone(), e, bad_step);
}

#[test]
fn serde_roundtrip_and_determinism_under_edge_permutation() {
    let sheaf_a = frustrated_sign_flip_triangle();
    let mut sheaf_b = sheaf_a.clone();
    sheaf_b.restrictions.reverse();
    let input_a = mk_input(
        sheaf_a,
        Map::new(),
        pin("u", &[1.0]),
        SheafDiffusionConfig::default(),
    );
    let input_b = SheafDiffusionInput {
        sheaf: sheaf_b,
        ..input_a.clone()
    };
    let rep_a = solve_sheaf_diffusion(&input_a).expect("a");
    let rep_b = solve_sheaf_diffusion(&input_b).expect("b");
    assert_eq!(rep_a, rep_b);
    let s_in = serde_json::to_string(&input_a).expect("ser");
    assert_eq!(
        input_a,
        serde_json::from_str::<SheafDiffusionInput>(&s_in).expect("de")
    );
    let s_rep = serde_json::to_string(&rep_a).expect("ser");
    let rep_rt: SheafDiffusionReport = serde_json::from_str(&s_rep).expect("de");
    assert_eq!(rep_a.stalk_values, rep_rt.stalk_values);
    assert_eq!(
        (rep_a.solver, rep_a.converged, rep_a.status),
        (rep_rt.solver, rep_rt.converged, rep_rt.status)
    );
    assert_eq!(
        (rep_a.iterations_used, rep_a.has_pins),
        (rep_rt.iterations_used, rep_rt.has_pins)
    );
    assert_eq!(
        (rep_a.effective_step_size, &rep_a.obstructions),
        (rep_rt.effective_step_size, &rep_rt.obstructions)
    );
    let lb_a = rep_a.certified_energy_lower_bound.expect("lb_a");
    let lb_rt = rep_rt.certified_energy_lower_bound.expect("lb_rt");
    assert!((lb_a - lb_rt).abs() < 1e-15);
    assert!((rep_a.dirichlet_energy - rep_rt.dirichlet_energy).abs() < 1e-15);
    assert!((rep_a.residual_norm - rep_rt.residual_norm).abs() < 1e-15);
    assert!((rep_a.relative_residual_norm - rep_rt.relative_residual_norm).abs() < 1e-15);
    assert_edge_witnesses_close(&rep_a, &rep_rt);
    assert!(serde_json::from_str::<SheafDiffusionConfig>(
        r#"{"solver":"conjugate_gradient","extra":true}"#
    )
    .is_err());
}

fn assert_edge_witnesses_close(a: &SheafDiffusionReport, b: &SheafDiffusionReport) {
    assert_eq!(a.edge_disagreements.len(), b.edge_disagreements.len());
    for (wa, wb) in a.edge_disagreements.iter().zip(b.edge_disagreements.iter()) {
        assert_eq!(
            (&wa.edge_id, &wa.from_vertex, &wa.to_vertex),
            (&wb.edge_id, &wb.from_vertex, &wb.to_vertex)
        );
        assert!(
            (wa.norm - wb.norm).abs() < 1e-15 && (wa.squared_norm - wb.squared_norm).abs() < 1e-15
        );
    }
}
