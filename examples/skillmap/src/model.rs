//! Data model and default Rust curriculum for SkillMap Tutor.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

/// A single skill node in the curriculum prerequisite DAG.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Skill {
    /// Stable identifier (used in CLI flags and state files).
    pub id: String,
    /// Short human-readable title.
    pub title: String,
    /// One-line description of what mastery means.
    pub description: String,
    /// Prerequisite skill identifiers.
    #[serde(default)]
    pub prerequisites: Vec<String>,
    /// Estimated minutes to study this skill from scratch.
    pub study_minutes: u32,
}

/// A multiple-choice diagnostic question testing one or more skills.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Question {
    /// Stable identifier.
    pub id: String,
    /// Prompt shown to the learner.
    pub prompt: String,
    /// Multiple-choice answer options.
    pub choices: Vec<String>,
    /// Zero-based index of the correct choice.
    pub correct_index: usize,
    /// Explanation printed after answering.
    pub explanation: String,
    /// Skill identifiers tested by this question.
    pub skills: Vec<String>,
    /// Expected seconds needed to answer.
    pub est_seconds: u32,
    /// Diagnostic reliability: `P(correct | mastered)`.
    #[serde(default = "default_sensitivity")]
    pub p_correct_if_mastered: f64,
    /// Guess rate: `P(correct | not mastered)`.
    #[serde(default = "default_guess")]
    pub p_correct_if_unmastered: f64,
}

fn default_sensitivity() -> f64 {
    0.85
}

fn default_guess() -> f64 {
    0.25
}

/// A focused review lesson covering one or more skills.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Lesson {
    /// Stable identifier.
    pub id: String,
    /// Lesson title.
    pub title: String,
    /// Minutes required to complete the lesson.
    pub minutes: u32,
    /// Short takeaway / recommended exercise.
    pub summary: String,
    /// Coverage strength per skill (`0.0..=1.0`).
    pub covers: BTreeMap<String, f64>,
    /// Optional topic group label.
    #[serde(default)]
    pub group: Option<String>,
}

/// Complete swappable curriculum definition.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Curriculum {
    /// Curriculum title.
    pub title: String,
    /// Default target skill ID when `--goal` is omitted.
    pub default_goal: String,
    /// Ordered skills forming a DAG.
    pub skills: Vec<Skill>,
    /// Diagnostic question bank.
    pub questions: Vec<Question>,
    /// Review lesson library.
    pub lessons: Vec<Lesson>,
}

impl Curriculum {
    /// Loads a curriculum from a JSON file.
    pub fn from_json_file(path: &Path) -> Result<Self, String> {
        let raw = fs::read_to_string(path)
            .map_err(|e| format!("failed to read curriculum {}: {e}", path.display()))?;
        let curriculum: Self = serde_json::from_str(&raw)
            .map_err(|e| format!("failed to parse curriculum {}: {e}", path.display()))?;
        curriculum.validate()?;
        Ok(curriculum)
    }

    /// Validates internal references, probabilities, and uniqueness.
    pub fn validate(&self) -> Result<(), String> {
        let mut skill_ids = BTreeSet::new();
        for skill in &self.skills {
            if skill.id.trim().is_empty() {
                return Err("skill has empty id".to_owned());
            }
            if !skill_ids.insert(skill.id.as_str()) {
                return Err(format!("duplicate skill id: {}", skill.id));
            }
        }
        if !skill_ids.contains(self.default_goal.as_str()) {
            return Err(format!(
                "default_goal '{}' not found in skills",
                self.default_goal
            ));
        }
        for skill in &self.skills {
            for pre in &skill.prerequisites {
                if !skill_ids.contains(pre.as_str()) {
                    return Err(format!(
                        "skill '{}' references unknown prerequisite '{}'",
                        skill.id, pre
                    ));
                }
            }
        }
        let mut q_ids = BTreeSet::new();
        for q in &self.questions {
            if !q_ids.insert(q.id.as_str()) {
                return Err(format!("duplicate question id: {}", q.id));
            }
            if q.correct_index >= q.choices.len() {
                return Err(format!(
                    "question '{}' has out-of-range correct_index",
                    q.id
                ));
            }
            if q.skills.is_empty() {
                return Err(format!("question '{}' covers no skills", q.id));
            }
            for sid in &q.skills {
                if !skill_ids.contains(sid.as_str()) {
                    return Err(format!(
                        "question '{}' references unknown skill '{}'",
                        q.id, sid
                    ));
                }
            }
            if !(0.0 < q.p_correct_if_mastered && q.p_correct_if_mastered < 1.0)
                || !(0.0 < q.p_correct_if_unmastered && q.p_correct_if_unmastered < 1.0)
            {
                return Err(format!(
                    "question '{}' probabilities must lie strictly in (0, 1)",
                    q.id
                ));
            }
        }
        let mut l_ids = BTreeSet::new();
        for lesson in &self.lessons {
            if !l_ids.insert(lesson.id.as_str()) {
                return Err(format!("duplicate lesson id: {}", lesson.id));
            }
            if lesson.minutes == 0 {
                return Err(format!(
                    "lesson '{}' must take at least 1 minute",
                    lesson.id
                ));
            }
            for (sid, &weight) in &lesson.covers {
                if !skill_ids.contains(sid.as_str()) {
                    return Err(format!(
                        "lesson '{}' references unknown skill '{}'",
                        lesson.id, sid
                    ));
                }
                if !(0.0..=1.0).contains(&weight) {
                    return Err(format!(
                        "lesson '{}' coverage for '{}' must be in [0, 1]",
                        lesson.id, sid
                    ));
                }
            }
        }
        Ok(())
    }

    /// Returns a skill by ID.
    #[must_use]
    pub fn skill(&self, id: &str) -> Option<&Skill> {
        self.skills.iter().find(|s| s.id == id)
    }

    /// Returns a question by ID.
    #[must_use]
    pub fn question(&self, id: &str) -> Option<&Question> {
        self.questions.iter().find(|q| q.id == id)
    }

    /// Returns all transitive prerequisites of `goal`, including `goal`.
    #[must_use]
    pub fn ancestor_closure(&self, goal: &str) -> BTreeSet<String> {
        let mut visited = BTreeSet::new();
        let mut stack = vec![goal.to_owned()];
        while let Some(curr) = stack.pop() {
            if !visited.insert(curr.clone()) {
                continue;
            }
            if let Some(skill) = self.skill(&curr) {
                for pre in &skill.prerequisites {
                    if !visited.contains(pre) {
                        stack.push(pre.clone());
                    }
                }
            }
        }
        visited
    }

    /// Returns direct dependent count for every skill.
    #[must_use]
    pub fn dependent_counts(&self) -> BTreeMap<String, usize> {
        let mut counts: BTreeMap<String, usize> =
            self.skills.iter().map(|s| (s.id.clone(), 0)).collect();
        for skill in &self.skills {
            for pre in &skill.prerequisites {
                *counts.entry(pre.clone()).or_insert(0) += 1;
            }
        }
        counts
    }
}

/// One recorded answer in a learner's history.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct AnswerRecord {
    /// Question ID answered.
    pub question_id: String,
    /// Whether the learner answered correctly.
    pub correct: bool,
}

/// Persisted mastery state for a single learner.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LearnerProfile {
    /// Current mastery probability per skill (`0.05..=0.95`).
    pub mastery: BTreeMap<String, f64>,
    /// Questions answered so far.
    #[serde(default)]
    pub history: Vec<AnswerRecord>,
}

impl LearnerProfile {
    /// Initializes every skill at a neutral `0.50` prior.
    #[must_use]
    pub fn uniform_prior(curriculum: &Curriculum) -> Self {
        let mastery = curriculum
            .skills
            .iter()
            .map(|s| (s.id.clone(), 0.50))
            .collect();
        Self {
            mastery,
            history: Vec::new(),
        }
    }

    /// Returns the mastery probability for a skill (defaulting to `0.50`).
    #[must_use]
    pub fn mastery_of(&self, skill_id: &str) -> f64 {
        self.mastery.get(skill_id).copied().unwrap_or(0.50)
    }

    /// Returns the set of question IDs already answered.
    #[must_use]
    pub fn answered_ids(&self) -> BTreeSet<String> {
        self.history.iter().map(|r| r.question_id.clone()).collect()
    }

    /// Loads a profile from JSON if the file exists, otherwise returns a uniform prior.
    pub fn load_or_default(path: &Path, curriculum: &Curriculum) -> Result<Self, String> {
        if !path.exists() {
            return Ok(Self::uniform_prior(curriculum));
        }
        let raw = fs::read_to_string(path)
            .map_err(|e| format!("failed to read state {}: {e}", path.display()))?;
        let mut profile: Self = serde_json::from_str(&raw)
            .map_err(|e| format!("failed to parse state {}: {e}", path.display()))?;
        for skill in &curriculum.skills {
            profile.mastery.entry(skill.id.clone()).or_insert(0.50);
        }
        Ok(profile)
    }

    /// Saves the profile as pretty JSON.
    pub fn save_json(&self, path: &Path) -> Result<(), String> {
        let json = serde_json::to_string_pretty(self)
            .map_err(|e| format!("failed to serialize state: {e}"))?;
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)
                    .map_err(|e| format!("failed to create state dir {}: {e}", parent.display()))?;
            }
        }
        fs::write(path, json).map_err(|e| format!("failed to write state {}: {e}", path.display()))
    }
}

fn cover(items: &[(&str, f64)]) -> BTreeMap<String, f64> {
    items.iter().map(|(k, v)| ((*k).to_owned(), *v)).collect()
}

/// Built-in curriculum: Rust Ownership, Lifetimes, Traits & Concurrency (12 skills).
#[must_use]
pub fn default_rust_curriculum() -> Curriculum {
    let skills = vec![
        Skill {
            id: "move_semantics".to_owned(),
            title: "Move Semantics".to_owned(),
            description: "Ownership transfer, Copy vs non-Copy, Drop order.".to_owned(),
            prerequisites: vec![],
            study_minutes: 10,
        },
        Skill {
            id: "borrowing".to_owned(),
            title: "Borrowing Rules".to_owned(),
            description: "Shared (&T) vs exclusive (&mut T) aliasing rules.".to_owned(),
            prerequisites: vec!["move_semantics".to_owned()],
            study_minutes: 12,
        },
        Skill {
            id: "lifetimes_basic".to_owned(),
            title: "Basic Lifetimes".to_owned(),
            description: "Lifetime parameters, elision rules, dangling prevention.".to_owned(),
            prerequisites: vec!["borrowing".to_owned()],
            study_minutes: 15,
        },
        Skill {
            id: "nll_reborrow".to_owned(),
            title: "NLL & Reborrowing".to_owned(),
            description: "Non-lexical lifetimes and implicit &mut reborrowing.".to_owned(),
            prerequisites: vec!["lifetimes_basic".to_owned()],
            study_minutes: 12,
        },
        Skill {
            id: "traits_generics".to_owned(),
            title: "Traits & Generics".to_owned(),
            description: "Trait bounds, associated types, blanket impls.".to_owned(),
            prerequisites: vec!["move_semantics".to_owned()],
            study_minutes: 14,
        },
        Skill {
            id: "trait_objects".to_owned(),
            title: "Trait Objects (dyn)".to_owned(),
            description: "Dyn compatibility, vtables, lifetime bounds on dyn Trait.".to_owned(),
            prerequisites: vec!["traits_generics".to_owned(), "lifetimes_basic".to_owned()],
            study_minutes: 14,
        },
        Skill {
            id: "interior_mut".to_owned(),
            title: "Interior Mutability".to_owned(),
            description: "Cell, RefCell, Mutex, RwLock, and aliasing safety.".to_owned(),
            prerequisites: vec!["borrowing".to_owned()],
            study_minutes: 15,
        },
        Skill {
            id: "send_sync".to_owned(),
            title: "Send & Sync".to_owned(),
            description: "Auto-traits, thread safety, Rc vs Arc, MutexGuard.".to_owned(),
            prerequisites: vec!["interior_mut".to_owned(), "traits_generics".to_owned()],
            study_minutes: 16,
        },
        Skill {
            id: "variance_subtyping".to_owned(),
            title: "Variance & Subtyping".to_owned(),
            description: "Covariant, contravariant, and invariant lifetime positions.".to_owned(),
            prerequisites: vec!["nll_reborrow".to_owned(), "interior_mut".to_owned()],
            study_minutes: 20,
        },
        Skill {
            id: "hrtb".to_owned(),
            title: "HRTB (for<'a>)".to_owned(),
            description: "Higher-ranked trait bounds for closures and generic callbacks."
                .to_owned(),
            prerequisites: vec!["variance_subtyping".to_owned(), "trait_objects".to_owned()],
            study_minutes: 18,
        },
        Skill {
            id: "pin_unpin".to_owned(),
            title: "Pin & Unpin".to_owned(),
            description: "Self-referential structs, pinning projections, PhantomPinned.".to_owned(),
            prerequisites: vec!["nll_reborrow".to_owned(), "interior_mut".to_owned()],
            study_minutes: 20,
        },
        Skill {
            id: "async_borrows".to_owned(),
            title: "Async Borrows & Send Futures".to_owned(),
            description: "Borrows across .await, Send futures, pinned async streams.".to_owned(),
            prerequisites: vec![
                "send_sync".to_owned(),
                "hrtb".to_owned(),
                "pin_unpin".to_owned(),
            ],
            study_minutes: 22,
        },
    ];

    let questions = vec![
        Question {
            id: "q_move_01".to_owned(),
            prompt: "You pass a String `s` by value to `consume(s)` and then print `s`. What happens?".to_owned(),
            choices: vec![
                "It prints `s` because String implements Copy".to_owned(),
                "Compile error: value borrowed after move".to_owned(),
                "Runtime panic on double free".to_owned(),
                "Prints an empty string".to_owned(),
            ],
            correct_index: 1,
            explanation: "String owns heap memory and is not Copy; passing by value moves ownership into `consume`.".to_owned(),
            skills: vec!["move_semantics".to_owned()],
            est_seconds: 25,
            p_correct_if_mastered: 0.90,
            p_correct_if_unmastered: 0.25,
        },
        Question {
            id: "q_borrow_01".to_owned(),
            prompt: "Which combination is allowed simultaneously over the same value `v` (without interior mutability)?".to_owned(),
            choices: vec![
                "One `&mut v` and one `&v`".to_owned(),
                "Two `&mut v` references".to_owned(),
                "Multiple `&v` references".to_owned(),
                "Moving `v` while `&v` is still used".to_owned(),
            ],
            correct_index: 2,
            explanation: "Rust allows either any number of shared `&T` references OR a single exclusive `&mut T` reference.".to_owned(),
            skills: vec!["borrowing".to_owned(), "move_semantics".to_owned()],
            est_seconds: 30,
            p_correct_if_mastered: 0.88,
            p_correct_if_unmastered: 0.25,
        },
        Question {
            id: "q_life_01".to_owned(),
            prompt: "In `fn first<'a>(x: &'a str, y: &str) -> &'a str`, what does `'a` guarantee?".to_owned(),
            choices: vec![
                "The return value lives as long as `y`".to_owned(),
                "The return value cannot outlive `x`".to_owned(),
                "Both `x` and `y` must be `'static`".to_owned(),
                "The function allocates a new String".to_owned(),
            ],
            correct_index: 1,
            explanation: "Only `x` shares lifetime `'a` with the return type, so the caller can drop `y` independently.".to_owned(),
            skills: vec!["lifetimes_basic".to_owned(), "borrowing".to_owned()],
            est_seconds: 35,
            p_correct_if_mastered: 0.86,
            p_correct_if_unmastered: 0.25,
        },
        Question {
            id: "q_nll_01".to_owned(),
            prompt: "Why does `let r = &x; use(r); x = 5;` compile in Rust 2021 even though `r` is still in lexical scope?".to_owned(),
            choices: vec![
                "`i32` bypasses the borrow checker".to_owned(),
                "NLL ends `r`'s borrow at its last use (`use(r)`)".to_owned(),
                "`r` is automatically cloned".to_owned(),
                "Assignment creates a new variable automatically".to_owned(),
            ],
            correct_index: 1,
            explanation: "Non-Lexical Lifetimes (NLL) track control-flow liveness rather than lexical block braces.".to_owned(),
            skills: vec!["nll_reborrow".to_owned(), "lifetimes_basic".to_owned()],
            est_seconds: 35,
            p_correct_if_mastered: 0.86,
            p_correct_if_unmastered: 0.25,
        },
        Question {
            id: "q_reborrow_01".to_owned(),
            prompt: "When you call `helper(r)` where `r: &mut i32` and then use `r` again, why wasn't `r` moved?".to_owned(),
            choices: vec![
                "`&mut T` implements `Copy`".to_owned(),
                "Rust implicitly reborrows `&mut *r` for the call".to_owned(),
                "Functions always clone mutable references".to_owned(),
                "`helper` returns `r` implicitly".to_owned(),
            ],
            correct_index: 1,
            explanation: "`&mut T` is NOT `Copy`; Rust inserts an implicit reborrow `&mut *r` when the target type is known to be `&mut T`.".to_owned(),
            skills: vec!["nll_reborrow".to_owned()],
            est_seconds: 40,
            p_correct_if_mastered: 0.85,
            p_correct_if_unmastered: 0.25,
        },
        Question {
            id: "q_traits_01".to_owned(),
            prompt: "When should you prefer an associated type (`type Item;`) over a generic parameter (`trait Foo<T>`)?".to_owned(),
            choices: vec![
                "When a single type should have only one natural impl (like Iterator::Item)".to_owned(),
                "When you want to implement the trait multiple times for different T".to_owned(),
                "Only when T is `'static`".to_owned(),
                "Associated types disable monomorphization".to_owned(),
            ],
            correct_index: 0,
            explanation: "Associated types express a functional dependency `Self -> Item`, avoiding redundant type annotations at call sites.".to_owned(),
            skills: vec!["traits_generics".to_owned()],
            est_seconds: 35,
            p_correct_if_mastered: 0.85,
            p_correct_if_unmastered: 0.25,
        },
        Question {
            id: "q_dyn_01".to_owned(),
            prompt: "Which trait method makes a trait NOT dyn-compatible (`dyn Trait`)?".to_owned(),
            choices: vec![
                "`fn len(&self) -> usize`".to_owned(),
                "`fn parse<T: FromStr>(&self, s: &str) -> Option<T>`".to_owned(),
                "`fn clear(&mut self)`".to_owned(),
                "`fn name(&self) -> &str`".to_owned(),
            ],
            correct_index: 1,
            explanation: "A generic method cannot be dispatched through a fixed-size vtable without erasing infinitely many instantiations.".to_owned(),
            skills: vec!["trait_objects".to_owned(), "traits_generics".to_owned()],
            est_seconds: 40,
            p_correct_if_mastered: 0.86,
            p_correct_if_unmastered: 0.25,
        },
        Question {
            id: "q_intmut_01".to_owned(),
            prompt: "What happens if you hold a `RefCell::borrow()` guard and call `borrow_mut()` on the same `RefCell`?".to_owned(),
            choices: vec![
                "Compile-time borrow checker error".to_owned(),
                "It silently waits until the read borrow ends".to_owned(),
                "Runtime panic (already borrowed)".to_owned(),
                "Undefined behavior".to_owned(),
            ],
            correct_index: 2,
            explanation: "`RefCell` enforces Rust's aliasing rules dynamically and panics on conflicting borrows.".to_owned(),
            skills: vec!["interior_mut".to_owned(), "borrowing".to_owned()],
            est_seconds: 30,
            p_correct_if_mastered: 0.88,
            p_correct_if_unmastered: 0.25,
        },
        Question {
            id: "q_sendsync_01".to_owned(),
            prompt: "Why is `RefCell<i32>` `Send` but NOT `Sync`?".to_owned(),
            choices: vec![
                "It uses heap allocation".to_owned(),
                "Moving it alone to another thread is safe, but concurrent `&RefCell` access races on its borrow counter".to_owned(),
                "It contains a raw pointer to thread-local storage".to_owned(),
                "`i32` is not `Sync`".to_owned(),
            ],
            correct_index: 1,
            explanation: "`RefCell`'s borrow flag is non-atomic, so `&RefCell` cannot safely be shared across threads, though ownership transfer is fine.".to_owned(),
            skills: vec!["send_sync".to_owned(), "interior_mut".to_owned()],
            est_seconds: 45,
            p_correct_if_mastered: 0.86,
            p_correct_if_unmastered: 0.25,
        },
        Question {
            id: "q_var_01".to_owned(),
            prompt: "What is the variance of `&'a mut T` with respect to `T`?".to_owned(),
            choices: vec![
                "Covariant in both `'a` and `T`".to_owned(),
                "Covariant in `'a`, invariant in `T`".to_owned(),
                "Contravariant in both `'a` and `T`".to_owned(),
                "Invariant in `'a`, covariant in `T`".to_owned(),
            ],
            correct_index: 1,
            explanation: "Because you can both read and write `T` through `&'a mut T`, shrinking or growing lifetimes inside `T` would be unsound.".to_owned(),
            skills: vec!["variance_subtyping".to_owned(), "nll_reborrow".to_owned()],
            est_seconds: 50,
            p_correct_if_mastered: 0.85,
            p_correct_if_unmastered: 0.20,
        },
        Question {
            id: "q_var_02".to_owned(),
            prompt: "Why does `struct Holder<'a>(&'a mut &'a str);` often cause 'borrowed value does not live long enough'?".to_owned(),
            choices: vec![
                "String slices cannot be mutated".to_owned(),
                "Using the same `'a` on an outer `&'a mut` forces the inner lifetime to be invariant and extend to the whole Holder".to_owned(),
                "Structs cannot hold nested references".to_owned(),
                "`Holder` does not derive `Copy`".to_owned(),
            ],
            correct_index: 1,
            explanation: "Equating the outer `&mut` lifetime with an invariant inner `'a` pins the mutable borrow for the entire `'a` scope.".to_owned(),
            skills: vec!["variance_subtyping".to_owned(), "interior_mut".to_owned()],
            est_seconds: 55,
            p_correct_if_mastered: 0.84,
            p_correct_if_unmastered: 0.20,
        },
        Question {
            id: "q_hrtb_01".to_owned(),
            prompt: "When do you need `F: for<'a> Fn(&'a str) -> &'a str` instead of `fn run<'a, F: Fn(&'a str) -> &'a str>`?".to_owned(),
            choices: vec![
                "When `run` creates a local `String` and passes `&local` to `F` inside `run`".to_owned(),
                "When `F` captures a `'static` constant".to_owned(),
                "Only when returning `Box<dyn Fn>`".to_owned(),
                "They are always identical".to_owned(),
            ],
            correct_index: 0,
            explanation: "A caller-chosen `'a` always outlives `run`'s stack frame; `for<'a>` requires `F` to work for *any* lifetime chosen inside `run`.".to_owned(),
            skills: vec!["hrtb".to_owned(), "trait_objects".to_owned()],
            est_seconds: 55,
            p_correct_if_mastered: 0.85,
            p_correct_if_unmastered: 0.20,
        },
        Question {
            id: "q_pin_01".to_owned(),
            prompt: "If `T: Unpin`, what can you safely do with `Pin<&mut T>`?".to_owned(),
            choices: vec![
                "Nothing without `unsafe`".to_owned(),
                "Obtain `&mut T` directly in safe Rust via `Pin::get_mut`".to_owned(),
                "Move `T` only if `T: Copy`".to_owned(),
                "Convert it into `Pin<&'static T>`".to_owned(),
            ],
            correct_index: 1,
            explanation: "`Unpin` asserts that moving `T` after pinning cannot invalidate internal invariants, so safe `Pin::get_mut` exposes `&mut T`.".to_owned(),
            skills: vec!["pin_unpin".to_owned()],
            est_seconds: 45,
            p_correct_if_mastered: 0.85,
            p_correct_if_unmastered: 0.25,
        },
        Question {
            id: "q_pin_02".to_owned(),
            prompt: "Why do `async fn` state machines generally become `!Unpin`?".to_owned(),
            choices: vec![
                "Every async function uses OS threads".to_owned(),
                "Local variables borrowed across `.await` points may create self-references inside the generated future struct".to_owned(),
                "Futures cannot implement `Drop`".to_owned(),
                "To prevent cloning the future".to_owned(),
            ],
            correct_index: 1,
            explanation: "Moving a self-referential generator struct would leave internal pointers dangling, so `Pin` locks its memory address.".to_owned(),
            skills: vec!["pin_unpin".to_owned(), "async_borrows".to_owned()],
            est_seconds: 45,
            p_correct_if_mastered: 0.86,
            p_correct_if_unmastered: 0.25,
        },
        Question {
            id: "q_async_01".to_owned(),
            prompt: "Why does holding a `std::sync::MutexGuard` across `.await` break `tokio::spawn`?".to_owned(),
            choices: vec![
                "`MutexGuard` is `!Send`, making the generated future `!Send`".to_owned(),
                "`.await` drops all guards immediately".to_owned(),
                "`MutexGuard` is `!Unpin`".to_owned(),
                "`tokio::spawn` forbids all references".to_owned(),
            ],
            correct_index: 0,
            explanation: "A guard live across `.await` is stored inside the future state; because `MutexGuard` is `!Send`, the whole future is `!Send`.".to_owned(),
            skills: vec!["async_borrows".to_owned(), "send_sync".to_owned()],
            est_seconds: 45,
            p_correct_if_mastered: 0.87,
            p_correct_if_unmastered: 0.25,
        },
        Question {
            id: "q_combo_01".to_owned(),
            prompt: "Which combo is needed to store an async callback `Box<dyn for<'a> Fn(&'a Req) -> Pin<Box<dyn Future<Output = ()> + Send + 'a>> + Send + Sync>`?".to_owned(),
            choices: vec![
                "Only `Copy` and `Clone`".to_owned(),
                "HRTB (`for<'a>`), pinned boxed trait object future, and `Send + Sync` bounds".to_owned(),
                "`RefCell` and `Rc`".to_owned(),
                "Invariant `'static` lifetime only".to_owned(),
            ],
            correct_index: 1,
            explanation: "Returning a future that borrows the argument `'a` requires HRTB, pinning for polling, and `Send + Sync` for multi-thread executors.".to_owned(),
            skills: vec![
                "hrtb".to_owned(),
                "pin_unpin".to_owned(),
                "async_borrows".to_owned(),
            ],
            est_seconds: 60,
            p_correct_if_mastered: 0.84,
            p_correct_if_unmastered: 0.20,
        },
    ];

    let lessons = vec![
        Lesson {
            id: "l_ownership_core".to_owned(),
            title: "Ownership & Borrowing Quick Lab".to_owned(),
            minutes: 8,
            summary: "Fix 5 compiler errors involving moves, `&T`, and `&mut T`.".to_owned(),
            covers: cover(&[("move_semantics", 0.9), ("borrowing", 0.85)]),
            group: Some("core".to_owned()),
        },
        Lesson {
            id: "l_lifetimes_nll".to_owned(),
            title: "Lifetimes, Elision & NLL".to_owned(),
            minutes: 10,
            summary: "Trace borrow regions under NLL and practice reborrowing.".to_owned(),
            covers: cover(&[("lifetimes_basic", 0.85), ("nll_reborrow", 0.90)]),
            group: Some("lifetimes".to_owned()),
        },
        Lesson {
            id: "l_traits_dyn".to_owned(),
            title: "Traits, Generics & dyn Compatibility".to_owned(),
            minutes: 12,
            summary:
                "Refactor a generic trait into an object-safe interface with associated types."
                    .to_owned(),
            covers: cover(&[("traits_generics", 0.85), ("trait_objects", 0.90)]),
            group: Some("traits".to_owned()),
        },
        Lesson {
            id: "l_intmut_sendsync".to_owned(),
            title: "Interior Mutability & Send/Sync Matrix".to_owned(),
            minutes: 10,
            summary: "Classify Cell, RefCell, Rc, Arc, Mutex, RwLock across threads.".to_owned(),
            covers: cover(&[("interior_mut", 0.85), ("send_sync", 0.90)]),
            group: Some("concurrency".to_owned()),
        },
        Lesson {
            id: "l_variance_drill".to_owned(),
            title: "Variance & `&'a mut &'a T` Workshop".to_owned(),
            minutes: 10,
            summary: "Draw subtyping tables for `&T`, `&mut T`, `fn(T)`, and `Cell<T>`.".to_owned(),
            covers: cover(&[("variance_subtyping", 0.95), ("nll_reborrow", 0.45)]),
            group: Some("lifetimes".to_owned()),
        },
        Lesson {
            id: "l_hrtb_callbacks".to_owned(),
            title: "HRTB (`for<'a>`) Closure & Callback Patterns".to_owned(),
            minutes: 8,
            summary: "Rewrite broken lifetime-parameterized helpers using `for<'a>` bounds."
                .to_owned(),
            covers: cover(&[("hrtb", 0.90), ("trait_objects", 0.40)]),
            group: Some("traits".to_owned()),
        },
        Lesson {
            id: "l_pin_deep".to_owned(),
            title: "Pin, Unpin & Self-Referential Futures".to_owned(),
            minutes: 12,
            summary: "Build a toy `PhantomPinned` struct and inspect `Pin::get_mut`.".to_owned(),
            covers: cover(&[("pin_unpin", 0.95), ("async_borrows", 0.45)]),
            group: Some("async".to_owned()),
        },
        Lesson {
            id: "l_async_send".to_owned(),
            title: "Async Borrows & Send Future Debugging".to_owned(),
            minutes: 10,
            summary: "Eliminate `!Send` guards held across `.await` using scoped blocks."
                .to_owned(),
            covers: cover(&[("async_borrows", 0.90), ("send_sync", 0.45)]),
            group: Some("async".to_owned()),
        },
        Lesson {
            id: "l_combo_type_clinic".to_owned(),
            title: "Advanced Lifetime Clinic: Variance + HRTB + Pin".to_owned(),
            minutes: 18,
            summary: "Hands-on clinic resolving real async callback compiler errors in one pass."
                .to_owned(),
            covers: cover(&[
                ("variance_subtyping", 0.75),
                ("hrtb", 0.85),
                ("pin_unpin", 0.80),
                ("async_borrows", 0.60),
            ]),
            group: Some("clinic".to_owned()),
        },
        Lesson {
            id: "l_micro_variance".to_owned(),
            title: "5-Min Variance Cheat Sheet".to_owned(),
            minutes: 5,
            summary: "Quick reference cards for covariance vs invariance triggers.".to_owned(),
            covers: cover(&[("variance_subtyping", 0.55)]),
            group: Some("lifetimes".to_owned()),
        },
        Lesson {
            id: "l_micro_hrtb".to_owned(),
            title: "5-Min HRTB Rule of Thumb".to_owned(),
            minutes: 5,
            summary: "Spot when a closure needs to outlive a local borrow.".to_owned(),
            covers: cover(&[("hrtb", 0.55)]),
            group: Some("traits".to_owned()),
        },
        Lesson {
            id: "l_micro_pin".to_owned(),
            title: "6-Min Pinning Mental Model".to_owned(),
            minutes: 6,
            summary: "Why `pin!()` works and when `Unpin` saves you.".to_owned(),
            covers: cover(&[("pin_unpin", 0.60)]),
            group: Some("async".to_owned()),
        },
    ];

    Curriculum {
        title: "Rust Ownership, Lifetimes, Traits & Concurrency".to_owned(),
        default_goal: "async_borrows".to_owned(),
        skills,
        questions,
        lessons,
    }
}
