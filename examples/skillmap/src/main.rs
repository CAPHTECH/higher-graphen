//! Zero-dependency CLI entry point for SkillMap Tutor.

use skillmap_tutor::engine::{
    analyze_curriculum_fca, compute_learning_plan, compute_review_plan, find_question,
    recommend_next_question, record_answer,
};
use skillmap_tutor::model::{default_rust_curriculum, Curriculum, LearnerProfile};
use std::collections::BTreeSet;
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

fn main() -> ExitCode {
    match run(std::env::args().skip(1).collect()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(msg) => {
            eprintln!("error: {msg}");
            ExitCode::FAILURE
        }
    }
}

fn usage() -> &'static str {
    "Usage: skillmap-tutor <command> [options]

Commands:
  map      [--curriculum PATH] [--goal SKILL] [--json]
  diagnose [--curriculum PATH] [--state PATH] [--goal SKILL] [--max N]
  plan     [--curriculum PATH] [--state PATH] [--goal SKILL] [--threshold F] [--json]
  review   [--curriculum PATH] [--state PATH] [--goal SKILL] [--minutes N] [--json]
  demo     [--curriculum PATH] [--goal SKILL] [--minutes N]
"
}

fn next_arg(args: &[String], idx: &mut usize, flag: &str) -> Result<String, String> {
    *idx += 1;
    args.get(*idx)
        .cloned()
        .ok_or_else(|| format!("missing value for {flag}"))
}

fn load_curriculum(path: Option<&PathBuf>) -> Result<Curriculum, String> {
    match path {
        Some(p) => Curriculum::from_json_file(p),
        None => {
            let c = default_rust_curriculum();
            c.validate()?;
            Ok(c)
        }
    }
}

fn run(args: Vec<String>) -> Result<(), String> {
    let Some(cmd) = args.first().map(String::as_str) else {
        print!("{}", usage());
        return Ok(());
    };
    if cmd == "-h" || cmd == "--help" || cmd == "help" {
        print!("{}", usage());
        return Ok(());
    }

    let mut curriculum_path: Option<PathBuf> = None;
    let mut state_path = PathBuf::from(".skillmap_state.json");
    let mut goal: Option<String> = None;
    let mut max_questions: usize = 6;
    let mut threshold: f64 = 0.75;
    let mut minutes: u32 = 25;
    let mut as_json = false;

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--curriculum" => {
                curriculum_path = Some(PathBuf::from(next_arg(&args, &mut i, "--curriculum")?))
            }
            "--state" => state_path = PathBuf::from(next_arg(&args, &mut i, "--state")?),
            "--goal" => goal = Some(next_arg(&args, &mut i, "--goal")?),
            "--max" => {
                max_questions = next_arg(&args, &mut i, "--max")?
                    .parse::<usize>()
                    .map_err(|_| "invalid --max integer".to_owned())?;
            }
            "--threshold" => {
                threshold = next_arg(&args, &mut i, "--threshold")?
                    .parse::<f64>()
                    .map_err(|_| "invalid --threshold float".to_owned())?;
            }
            "--minutes" => {
                minutes = next_arg(&args, &mut i, "--minutes")?
                    .parse::<u32>()
                    .map_err(|_| "invalid --minutes integer".to_owned())?;
            }
            "--json" => as_json = true,
            "-h" | "--help" => {
                print!("{}", usage());
                return Ok(());
            }
            other => return Err(format!("unknown option: {other}\n\n{}", usage())),
        }
        i += 1;
    }

    let curriculum = load_curriculum(curriculum_path.as_ref())?;
    let goal_id = goal.unwrap_or_else(|| curriculum.default_goal.clone());

    match cmd {
        "map" => cmd_map(&curriculum, &goal_id, as_json),
        "diagnose" => cmd_diagnose(&curriculum, &state_path, &goal_id, max_questions),
        "plan" => {
            let profile = LearnerProfile::load_or_default(&state_path, &curriculum)?;
            cmd_plan(&curriculum, &profile, &goal_id, threshold, as_json)
        }
        "review" => {
            let profile = LearnerProfile::load_or_default(&state_path, &curriculum)?;
            cmd_review(&curriculum, &profile, Some(&goal_id), minutes, as_json)
        }
        "demo" => cmd_demo(&curriculum, &goal_id, minutes),
        other => Err(format!("unknown command: {other}\n\n{}", usage())),
    }
}

fn cmd_map(curriculum: &Curriculum, goal: &str, as_json: bool) -> Result<(), String> {
    let fca = analyze_curriculum_fca(curriculum)?;
    let cone = curriculum.ancestor_closure(goal);
    if as_json {
        let out = serde_json::json!({
            "title": curriculum.title,
            "goal": goal,
            "goal_cone_size": cone.len(),
            "fca": fca,
        });
        println!(
            "{}",
            serde_json::to_string_pretty(&out).map_err(|e| e.to_string())?
        );
        return Ok(());
    }

    println!("Curriculum: {}", curriculum.title);
    println!(
        "Goal: {goal} ({}/{} skills in prerequisite cone)",
        cone.len(),
        curriculum.skills.len()
    );
    println!(
        "FCA Concept Lattice: {} concepts, {} Hasse edges{}",
        fca.concept_count,
        fca.hasse_edge_count,
        if fca.truncated { " (truncated)" } else { "" }
    );
    if !fca.equivalent_skill_groups.is_empty() {
        println!("Equivalent-prereq skill groups:");
        for g in &fca.equivalent_skill_groups {
            println!("  - {}", g.join(" == "));
        }
    }
    if !fca.bundled_prerequisite_groups.is_empty() {
        println!("Always-co-required prerequisite bundles:");
        for g in &fca.bundled_prerequisite_groups {
            println!("  - {}", g.join(" + "));
        }
    }
    println!("\nSkills (* = in goal cone):");
    for skill in &curriculum.skills {
        let mark = if cone.contains(&skill.id) { "*" } else { " " };
        let pres = if skill.prerequisites.is_empty() {
            "-".to_owned()
        } else {
            skill.prerequisites.join(", ")
        };
        println!(
            "  {mark} {:<20} {:>2}m  prereq: {pres}",
            skill.id, skill.study_minutes
        );
    }
    Ok(())
}

fn cmd_diagnose(
    curriculum: &Curriculum,
    state_path: &Path,
    goal: &str,
    max_questions: usize,
) -> Result<(), String> {
    let mut profile = LearnerProfile::load_or_default(state_path, curriculum)?;
    let mut asked = profile.answered_ids();
    let stdin = io::stdin();
    let mut reader = stdin.lock();
    let mut line = String::new();

    println!("Adaptive diagnostic for goal: {goal} (type 1..4 or q to quit)");
    for step in 1..=max_questions {
        let Some(rec) = recommend_next_question(curriculum, &profile, Some(goal), &asked)? else {
            println!(
                "Stopping early: remaining questions have non-positive net VOI (or all skills settled)."
            );
            break;
        };
        let q = find_question(curriculum, &rec.chosen.question_id)
            .ok_or_else(|| "recommended question missing".to_owned())?;
        println!(
            "\n[{step}/{max_questions}] {} (VOI gain={:.3}, net={:.3}, targets={})",
            q.id,
            rec.chosen.expected_info_gain,
            rec.chosen.net_value,
            rec.chosen.target_skills.join(", ")
        );
        println!("  {}", q.prompt);
        for (idx, choice) in q.choices.iter().enumerate() {
            println!("    {}) {choice}", idx + 1);
        }
        print!("Answer [1-{} or q]: ", q.choices.len());
        io::stdout().flush().map_err(|e| e.to_string())?;
        line.clear();
        if reader.read_line(&mut line).map_err(|e| e.to_string())? == 0 {
            break;
        }
        let trimmed = line.trim();
        if trimmed.eq_ignore_ascii_case("q") || trimmed.is_empty() {
            break;
        }
        let pick: usize = trimmed
            .parse()
            .map_err(|_| format!("invalid choice '{trimmed}'"))?;
        if pick == 0 || pick > q.choices.len() {
            return Err(format!(
                "choice {pick} out of range 1..={}",
                q.choices.len()
            ));
        }
        let correct = pick - 1 == q.correct_index;
        let update = record_answer(curriculum, &mut profile, &q.id, correct)?;
        asked.insert(q.id.clone());
        println!(
            "  {} (LLR={:+.2}) — {}",
            if correct { "CORRECT" } else { "WRONG" },
            update.log_likelihood_ratio,
            q.explanation
        );
        for d in &update.deltas {
            let tag = if d.propagated { " [prop]" } else { "" };
            println!(
                "    {:<20} {:.2} -> {:.2}{tag}",
                d.skill_id, d.before, d.after
            );
        }
    }

    profile.save_json(state_path)?;
    println!("\nSaved state to {}", state_path.display());
    Ok(())
}

fn cmd_plan(
    curriculum: &Curriculum,
    profile: &LearnerProfile,
    goal: &str,
    threshold: f64,
    as_json: bool,
) -> Result<(), String> {
    let plan = compute_learning_plan(curriculum, profile, goal, threshold)?;
    if as_json {
        println!(
            "{}",
            serde_json::to_string_pretty(&plan).map_err(|e| e.to_string())?
        );
        return Ok(());
    }
    println!(
        "Tropical DAG Learning Plan -> {} (threshold {:.2})",
        plan.goal, plan.mastery_threshold
    );
    println!(
        "  Minimum time-to-goal (makespan): {} min",
        plan.makespan_minutes
    );
    println!(
        "  Critical path: {}",
        if plan.critical_skills.is_empty() {
            "(already mastered)".to_owned()
        } else {
            plan.critical_skills.join(" -> ")
        }
    );
    println!(
        "  Sole bottlenecks (cutting 1m saves 1m): {}",
        if plan.sole_bottlenecks.is_empty() {
            "(none — parallel critical paths)".to_owned()
        } else {
            plan.sole_bottlenecks.join(", ")
        }
    );
    println!(
        "\n  {:<20} {:>6} {:>5} {:>7} {:>6}  role",
        "skill", "p", "rem", "window", "slack"
    );
    for step in &plan.steps {
        let role = if step.is_sole_bottleneck {
            "SOLE_BOTTLENECK"
        } else if step.is_critical && step.remaining_minutes > 0 {
            "critical"
        } else if step.remaining_minutes == 0 {
            "done"
        } else {
            "slack"
        };
        println!(
            "  {:<20} {:>6.2} {:>4}m {:>2}..{:>2}m {:>5}m  {role}",
            step.skill_id,
            step.mastery,
            step.remaining_minutes,
            step.earliest_start,
            step.earliest_finish,
            step.total_float
        );
    }
    Ok(())
}

fn cmd_review(
    curriculum: &Curriculum,
    profile: &LearnerProfile,
    goal: Option<&str>,
    budget_minutes: u32,
    as_json: bool,
) -> Result<(), String> {
    let plan = compute_review_plan(curriculum, profile, goal, budget_minutes)?;
    if as_json {
        println!(
            "{}",
            serde_json::to_string_pretty(&plan).map_err(|e| e.to_string())?
        );
        return Ok(());
    }
    println!(
        "Submodular Review Bundle ({} / {} min, gain={:.3}, approx>={:.3}):",
        plan.total_minutes, plan.budget_minutes, plan.total_gain, plan.approximation_guarantee
    );
    for (idx, lesson) in plan.selected.iter().enumerate() {
        let cov: Vec<String> = lesson
            .covers
            .iter()
            .map(|(k, v)| format!("{k}:{v:.2}"))
            .collect();
        println!(
            "  {}. {} ({}m, +gain={:.3}) [{}]",
            idx + 1,
            lesson.title,
            lesson.minutes,
            lesson.marginal_gain,
            cov.join(", ")
        );
        println!("     {}", lesson.summary);
    }
    if !plan.uncovered_skills.is_empty() {
        println!("  Uncovered skills: {}", plan.uncovered_skills.join(", "));
    }
    Ok(())
}

fn cmd_demo(curriculum: &Curriculum, goal: &str, budget_minutes: u32) -> Result<(), String> {
    println!("=== SkillMap Tutor Demo (simulated learner) ===\n");
    let fca = analyze_curriculum_fca(curriculum)?;
    println!(
        "[1/4 FCA] {} skills -> {} concepts, {} Hasse edges, {} equiv groups, {} bundled prereq groups",
        curriculum.skills.len(),
        fca.concept_count,
        fca.hasse_edge_count,
        fca.equivalent_skill_groups.len(),
        fca.bundled_prerequisite_groups.len()
    );
    for g in &fca.equivalent_skill_groups {
        println!("      equiv: {}", g.join(" == "));
    }
    for g in &fca.bundled_prerequisite_groups {
        println!("      bundle: {}", g.join(" + "));
    }

    // Simulated developer: solid on basics/traits/concurrency, weak on variance/hrtb/pin/async_borrows.
    let weak_skills: BTreeSet<&str> = ["variance_subtyping", "hrtb", "pin_unpin", "async_borrows"]
        .into_iter()
        .collect();
    let mut profile = LearnerProfile::uniform_prior(curriculum);
    let mut asked = BTreeSet::new();

    println!(
        "\n[2/4 VOI + Bayes] Running up to 8 adaptive diagnostic questions (auto-stops when net VOI <= 0):"
    );
    for step in 1..=8 {
        let Some(rec) = recommend_next_question(curriculum, &profile, Some(goal), &asked)? else {
            println!("  (auto-stopped: remaining questions have net VOI <= 0)");
            break;
        };
        let q = find_question(curriculum, &rec.chosen.question_id)
            .ok_or_else(|| "missing demo question".to_owned())?;
        let correct = !q
            .skills
            .iter()
            .any(|sid| weak_skills.contains(sid.as_str()));
        let update = record_answer(curriculum, &mut profile, &q.id, correct)?;
        asked.insert(q.id.clone());
        let runners: Vec<String> = rec
            .runner_ups
            .iter()
            .take(2)
            .map(|r| format!("{}({:.2})", r.question_id, r.net_value))
            .collect();
        println!(
            "  Q{step}: {:<14} VOI={:.3} net={:.3} => {:<7} (next: {})",
            q.id,
            rec.chosen.expected_info_gain,
            rec.chosen.net_value,
            if correct { "CORRECT" } else { "WRONG" },
            runners.join(", ")
        );
        let deltas: Vec<String> = update
            .deltas
            .iter()
            .map(|d| format!("{}:{:.2}->{:.2}", d.skill_id, d.before, d.after))
            .collect();
        println!("      {}", deltas.join("  "));
    }

    println!();
    print!("[3/4] ");
    cmd_plan(curriculum, &profile, goal, 0.75, false)?;

    println!();
    print!("[4/4] ");
    cmd_review(curriculum, &profile, Some(goal), budget_minutes, false)?;
    Ok(())
}
