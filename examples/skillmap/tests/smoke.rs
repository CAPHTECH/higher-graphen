//! Smoke tests verifying every HigherGraphen engine used by SkillMap Tutor.

use skillmap_tutor::engine::{
    analyze_curriculum_fca, compute_learning_plan, compute_review_plan, recommend_next_question,
    record_answer,
};
use skillmap_tutor::model::{default_rust_curriculum, Curriculum, LearnerProfile};
use std::collections::BTreeSet;

#[test]
fn curriculum_validates_and_roundtrips_json() {
    let curriculum = default_rust_curriculum();
    curriculum.validate().expect("default curriculum valid");
    let json = serde_json::to_string(&curriculum).expect("serialize");
    let parsed: Curriculum = serde_json::from_str(&json).expect("deserialize");
    assert_eq!(parsed, curriculum);
}

#[test]
fn fca_finds_prerequisite_equivalence_groups() {
    let curriculum = default_rust_curriculum();
    let fca = analyze_curriculum_fca(&curriculum).expect("fca");
    assert!(fca.concept_count > 0);
    assert!(fca.hasse_edge_count > 0);
    assert!(!fca.truncated);
    // `variance_subtyping` and `pin_unpin` share identical prerequisites (`nll_reborrow`, `interior_mut`).
    assert!(fca.equivalent_skill_groups.iter().any(|g| g
        .contains(&"variance_subtyping".to_owned())
        && g.contains(&"pin_unpin".to_owned())));
}

#[test]
fn voi_picks_question_and_bayes_updates_mastery() {
    let curriculum = default_rust_curriculum();
    let mut profile = LearnerProfile::uniform_prior(&curriculum);
    let asked = BTreeSet::new();
    let rec = recommend_next_question(&curriculum, &profile, Some("async_borrows"), &asked)
        .expect("voi")
        .expect("some question");
    assert!(rec.chosen.expected_info_gain > 0.0);
    assert!(rec.chosen.net_value > 0.0);
    let qid = rec.chosen.question_id.clone();
    let target = rec.chosen.target_skills[0].clone();

    let before = profile.mastery_of(&target);
    let update = record_answer(&curriculum, &mut profile, &qid, false).expect("record");
    assert!(update.log_likelihood_ratio < 0.0);
    assert!(profile.mastery_of(&target) < before);
    assert!(profile.mastery_of(&target) >= 0.05);
}

#[test]
fn noisy_and_wrong_answer_avoids_over_blaming_co_tested_skill() {
    let curriculum = default_rust_curriculum();
    let mut uniform = LearnerProfile::uniform_prior(&curriculum);
    record_answer(&curriculum, &mut uniform, "q_var_01", false).expect("record");
    let v_unif = uniform.mastery_of("variance_subtyping");
    let n_unif = uniform.mastery_of("nll_reborrow");
    assert!(v_unif > 0.25 && v_unif < 0.50);
    assert!(n_unif > 0.25 && n_unif < 0.50);

    let mut asymmetric = LearnerProfile::uniform_prior(&curriculum);
    asymmetric.mastery.insert("nll_reborrow".to_owned(), 0.90);
    asymmetric
        .mastery
        .insert("variance_subtyping".to_owned(), 0.50);
    record_answer(&curriculum, &mut asymmetric, "q_var_01", false).expect("record");
    assert!(asymmetric.mastery_of("nll_reborrow") > 0.75);
    assert!(asymmetric.mastery_of("variance_subtyping") < 0.30);
}

#[test]
fn voi_auto_stops_when_net_value_non_positive() {
    let mut curriculum = default_rust_curriculum();
    // Make every question slow relative to its information gain while keeping skills strictly unsettled (< 0.85).
    for q in &mut curriculum.questions {
        q.est_seconds = 600;
    }
    let mut near_settled = LearnerProfile::uniform_prior(&curriculum);
    for skill in &curriculum.skills {
        near_settled.mastery.insert(skill.id.clone(), 0.84);
    }
    let asked = BTreeSet::new();
    let rec = recommend_next_question(&curriculum, &near_settled, Some("async_borrows"), &asked)
        .expect("voi");
    assert!(rec.is_none());

    let curriculum = default_rust_curriculum();
    let mut mastered = LearnerProfile::uniform_prior(&curriculum);
    for skill in &curriculum.skills {
        mastered.mastery.insert(skill.id.clone(), 0.90);
    }
    let rec_mastered =
        recommend_next_question(&curriculum, &mastered, Some("async_borrows"), &asked)
            .expect("voi");
    assert!(rec_mastered.is_none());
}

#[test]
fn tropical_plan_identifies_sole_bottleneck() {
    let curriculum = default_rust_curriculum();
    let mut profile = LearnerProfile::uniform_prior(&curriculum);
    // Master everything except `move_semantics` and `async_borrows` so both are sole bottlenecks.
    for skill in &curriculum.skills {
        profile.mastery.insert(skill.id.clone(), 0.90);
    }
    profile.mastery.insert("move_semantics".to_owned(), 0.10);
    profile.mastery.insert("async_borrows".to_owned(), 0.10);

    let plan = compute_learning_plan(&curriculum, &profile, "async_borrows", 0.75).expect("plan");
    assert!(plan.makespan_minutes > 0);
    assert!(plan.sole_bottlenecks.contains(&"move_semantics".to_owned()));
    assert!(plan.sole_bottlenecks.contains(&"async_borrows".to_owned()));
}

#[test]
fn submodular_review_respects_budget_and_prefers_gaps() {
    let curriculum = default_rust_curriculum();
    let mut profile = LearnerProfile::uniform_prior(&curriculum);
    for skill in &curriculum.skills {
        profile.mastery.insert(skill.id.clone(), 0.92);
    }
    profile
        .mastery
        .insert("variance_subtyping".to_owned(), 0.10);
    profile.mastery.insert("hrtb".to_owned(), 0.12);
    profile.mastery.insert("pin_unpin".to_owned(), 0.15);

    let review =
        compute_review_plan(&curriculum, &profile, Some("async_borrows"), 20).expect("review");
    assert!(review.total_minutes <= 20);
    assert!(!review.selected.is_empty());
    assert!(review.total_gain > 0.0);
    assert!(review.approximation_guarantee > 0.0);
    // The clinic lesson covers all three weak skills in 18 minutes.
    assert_eq!(review.selected[0].lesson_id, "l_combo_type_clinic");
}
