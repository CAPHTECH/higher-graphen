# SkillMap Tutor (`examples/skillmap`)

A zero-new-dependency adaptive CLI learning coach built on five HigherGraphen mathematical primitives:

1. **Formal Concept Analysis (FCA)** — analyzes the curriculum's transitive prerequisite lattice to surface equivalent-prerequisite skill groups and always-co-required bundles.
2. **Multi-claim Value of Information (VOI)** — scores unanswered diagnostic questions by exact Bayesian expected posterior binary-entropy reduction per second, auto-stopping once `net_value <= 0`.
3. **Noisy-AND Bayesian Confidence Updates** — snapshots priors before updating so co-tested skills are evaluated symmetrically without over-blaming mastered prerequisites, with gentle damped log-odds propagation along prerequisite edges.
4. **Tropical Max-Plus DAG Critical Path** — models remaining study minutes in a prerequisite DAG to report minimum time-to-goal (`makespan`), slack, and sole-bottleneck skills whose improvement strictly reduces makespan.
5. **Submodular Knapsack Maximization** — packs overlapping review lessons into a fixed minute budget with diminishing-returns (`max` coverage) semantics.

The built-in curriculum covers **Rust Ownership, Lifetimes, Traits & Concurrency** (12 skills, 16 diagnostic MCQs, 12 review lessons) and can be swapped with any conforming JSON file via `--curriculum PATH`.

## Quickstart

```bash
# Inspect the skill DAG and FCA prerequisite lattice
cargo run -q -p skillmap-tutor -- map --goal async_borrows

# Run an end-to-end simulated adaptive session (FCA -> VOI/Bayes -> Tropical -> Submodular)
cargo run -q -p skillmap-tutor -- demo --goal async_borrows --minutes 25

# Interactive diagnostic session (persists mastery state to .skillmap_state.json)
cargo run -q -p skillmap-tutor -- diagnose --goal async_borrows --max 6

# Recompute critical path and sole bottlenecks from saved state
cargo run -q -p skillmap-tutor -- plan --goal async_borrows

# Pick a non-redundant review bundle for a fixed minute budget
cargo run -q -p skillmap-tutor -- review --goal async_borrows --minutes 25
```

Pass `--curriculum path/to/curriculum.json` to load a custom curriculum, `--state path/to/state.json` to choose a state file, or `--json` on `map`, `plan`, and `review` for machine-readable output.

## Tests

```bash
cargo test -p skillmap-tutor --all-targets
```
