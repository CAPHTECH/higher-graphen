//! LLM-friendly catalog, complete input contracts, and runnable examples for the 6 pilot primitives.

use super::{CATALOG_SCHEMA_ID, ENVELOPE_SCHEMA_ID, ERROR_SCHEMA_ID};
use serde_json::{json, Value};

pub(crate) fn catalog_json() -> Value {
    let mut entries = catalog_core_entries();
    entries.extend(catalog_geo_entries());
    entries.extend(catalog_alg_entries());
    entries.extend(catalog_ver_entries());
    entries.extend(catalog_opt_entries());
    json!({
        "schema": CATALOG_SCHEMA_ID,
        "envelope_schema": ENVELOPE_SCHEMA_ID,
        "error_schema": ERROR_SCHEMA_ID,
        "supports_compact": true,
        "invocation": "highergraphen primitive <name> [--input <path|->] [--output <path>] [--compact] [--audience ai_agent] [--max-tokens <n>] [--max-items <n>]",
        "primitives": entries
    })
}

fn entry(name: &str, category: &str, modes: &[&str], summary: &str) -> Value {
    json!({
        "name": name,
        "category": category,
        "modes": modes,
        "summary": summary,
        "schema_command": format!("highergraphen schema {name}"),
    })
}

fn catalog_core_entries() -> Vec<Value> {
    vec![
        entry("sat", "nl_logic", &["analyze", "solve", "mus", "mcs"], "Deterministic DPLL CNF SAT solver with exact MUS core and unreviewed MCS repairs."),
        entry("argumentation", "nl_logic", &["framework", "defeasible", "compare"], "Dung argumentation extensions (grounded/preferred/stable), priority-aware defeasible logic, and dual-theory defeasible comparison."),
        entry("ontology", "nl_logic", &["classify"], "Polynomial-time EL_bot description logic TBox subsumption, ABox consistency, and minimal justifications."),
        entry("deontic", "nl_logic", &["check", "revise"], "Conditional O/P/F norm conflict checker (P(a) & P(~a) is consistent) and versioned entrenchment AGM belief revision."),
        entry("constraint", "nl_logic", &["difference", "interval", "allen"], "Exact i64 difference constraints (lhs - rhs <= bound with negative-cycle witness), AC-3 interval CSP, and Allen 13-relation PC-2."),
        entry("voi", "evidence_opt", &["multi_claim"], "Multi-claim Value of Information ranking candidate questions/observations by expected uncertainty reduction minus cost."),
    ]
}

fn catalog_geo_entries() -> Vec<Value> {
    vec![
        entry("topology", "geometry_topology", &["complex", "distance"], "Z2 cell-complex homology and exact bottleneck/Wasserstein persistence diagram distances."),
        entry("dowker", "geometry_topology", &["homology"], "Dowker simplicial homology (H0, H1, H2 over Z2) over bipartite FormalContext relations."),
        entry("curvature", "geometry_topology", &["forman", "ollivier"], "Exact Shewchuk Forman-Ricci curvature and Ollivier-Ricci curvature over graphs and 2-complexes."),
        entry("transport", "geometry_topology", &["sinkhorn", "wasserstein"], "Log-domain Sinkhorn optimal transport and space Wasserstein distance."),
        entry("sheaf", "geometry_topology", &["cohomology", "typed", "diffusion"], "Cellular sheaf cohomology over F2, typed effect/layer/lock sheaves, and Dirichlet diffusion."),
        entry("spectral", "geometry_topology", &["hodge", "ppr", "resistance"], "Discrete Hodge 1-chain decomposition, local Personalized PageRank, and effective resistance."),
        entry("gluing", "geometry_topology", &["check", "detect"], "Local-to-global gluing checks and deterministic correspondence candidate detection."),
    ]
}

fn catalog_alg_entries() -> Vec<Value> {
    vec![
        entry("semiring", "algebra_incremental", &["tropical_min", "confidence", "why_provenance"], "Closed-semiring algebraic path solver and minimal why-provenance antichains."),
        entry("tropical", "algebra_incremental", &["max_cycle_mean", "dag_critical_path"], "Exact rational Karp maximum cycle mean and DAG critical path with sole-bottleneck sensitivity."),
        entry("order", "algebra_incremental", &["analyze"], "Finite partial-order consistency, antisymmetry cycle detection, and lattice bound candidates."),
        entry("fca", "algebra_incremental", &["lattice"], "Formal Concept Analysis (Ganter NextClosure) concept lattices and Hasse structure."),
        entry("egraph", "algebra_incremental", &["quotient"], "Deterministic Union-Find + congruence-closure e-graph quotient space compression."),
        entry("dbsp", "algebra_incremental", &["transitive_closure", "equijoin"], "Signed Z-set DBSP incremental equijoin and insert/delete transitive closure."),
    ]
}

fn catalog_ver_entries() -> Vec<Value> {
    vec![
        entry("petri", "verification_graphs", &["coverability", "invariants"], "Karp-Miller coverability analysis and exact i128 P/T-invariant bases."),
        entry("game", "verification_graphs", &["hodge"], "N-player normal-form game exact Kronecker Hodge decomposition and Nash/cycle analysis."),
        entry("abstract_interpretation", "verification_graphs", &["fixpoint"], "Conservative abstract-domain fixpoint iteration with widening events and loss regions."),
        entry("model_checking", "verification_graphs", &["reachability"], "Bounded finite-state reachability checking for forbidden states."),
        entry("slicing", "verification_graphs", &["post_dominators", "backward_slice", "noninterference"], "Post-dominators, backward slicing, and noninterference checks."),
        entry("graph_analytics", "verification_graphs", &["analyze", "cochange"], "Graph analytics (centrality/dominators/bridges) and Unreviewed temporal co-change coupling."),
    ]
}

fn catalog_opt_entries() -> Vec<Value> {
    vec![
        entry("causal", "evidence_opt", &["assess_pair", "assess_claim", "update_confidence"], "Conservative causal assessment (correlation vs intervention) and Bayesian confidence updates."),
        entry("prover", "evidence_opt", &["solve"], "Built-in bounded finite Boolean prover with explicit unknown/unsupported boundaries."),
        entry("optimization", "evidence_opt", &["pareto", "hitting_set", "submodular"], "Pareto optimization, minimum hitting set, and submodular knapsack maximization."),
        entry("mdl", "evidence_opt", &["summarize"], "Minimum Description Length (MDL) graph summarization (supernodes + corrections)."),
        entry("projection", "evidence_opt", &["budgeted"], "Budgeted hierarchical projection over SpaceSpec with explicit information-loss reports."),
    ]
}

pub(crate) fn schema_for(name: &str) -> Option<Value> {
    let mut schema = match name {
        "sat" => Some(schema_sat()),
        "argumentation" => Some(schema_argumentation()),
        "ontology" => Some(schema_ontology()),
        "deontic" => Some(schema_deontic()),
        "constraint" => Some(schema_constraint()),
        "voi" => Some(schema_voi()),
        other => super::schemas_geo::schema_for_geo(other)
            .or_else(|| super::schemas_alg::schema_for_alg(other))
            .or_else(|| super::schemas_ver::schema_for_ver(other))
            .or_else(|| super::schemas_opt::schema_for_opt(other)),
    }?;
    if let (Some(obj), Some(out_schema)) = (
        schema.as_object_mut(),
        super::schemas_output::output_schema_for(name),
    ) {
        obj.insert("output_schema".to_owned(), out_schema);
    }
    Some(schema)
}

fn schema_sat() -> Value {
    json!({
        "primitive": "sat",
        "description": "Checks propositional CNF satisfiability. Default mode 'analyze' returns SAT witness or UNSAT + exact MUS + unreviewed MCS repairs.",
        "modes": ["analyze", "solve", "mus", "mcs"],
        "notes": [
            "Clause IDs must be unique. Unknown fields are rejected.",
            "Set hard=true on mandatory rules that MCS repair may not drop.",
            "MCS candidates are returned in top-level unreviewed_candidates (not duplicated inside result.mcs)."
        ],
        "input_schema": {
            "mode": "optional: 'analyze' (default) | 'solve' | 'mus' | 'mcs'",
            "formula": {
                "space_id": "optional string Id",
                "clauses": [{
                    "id": "string Id (unique)",
                    "literals": [{ "variable": "string Id", "negated": "bool" }],
                    "hard": "optional bool (default false)"
                }]
            },
            "options": { "max_conflicts": "usize (default 100000)", "max_mcs": "usize (default 16)" }
        },
        "example_input": {
            "mode": "analyze",
            "formula": {
                "space_id": "demo",
                "clauses": [
                    { "id": "c1", "literals": [{ "variable": "a", "negated": false }] },
                    { "id": "c2", "literals": [{ "variable": "a", "negated": true }] }
                ]
            }
        }
    })
}

fn schema_argumentation() -> Value {
    json!({
        "primitive": "argumentation",
        "description": "Analyzes Dung abstract argumentation frameworks, priority-aware defeasible theories, or compares two defeasible branches over shared facts.",
        "modes": ["framework", "defeasible", "compare"],
        "notes": [
            "In 'defeasible' mode: rule strength is 'strict' | 'defeasible' | 'defeater'.",
            "Declare overrides via superiorities: [{ superior: rule_id, inferior: rule_id }].",
            "Counter-exceptions reinstate consistent base rules: only actually overridden rules appear in overridden_rules.",
            "In 'compare' mode: evaluate left_theory and right_theory over shared facts and optional space_id; emit sorted divergent_atoms and Unreviewed obstructions (High for opposite polarity, Medium otherwise).",
            "In 'compare' mode: status reflects inter-theory atom_tags divergence only (shared-fact contradictions or matching Ambiguous tags do not raise obstructions); run mode=defeasible to check per-theory internal contradictions or ambiguity.",
            "Pass --compact to omit empty extension/obstruction/comparison collections."
        ],
        "input_schema": {
            "mode=framework": {
                "mode": "framework",
                "framework": {
                    "space_id": "optional string Id",
                    "arguments": [{ "id": "string Id", "label": "optional string" }],
                    "attacks": [{ "attacker": "string Id", "target": "string Id" }],
                    "preferences": [{ "preferred": "string Id", "less_preferred": "string Id" }]
                }
            },
            "mode=defeasible": {
                "mode": "defeasible",
                "theory": {
                    "space_id": "optional string Id",
                    "facts": [{ "atom": "string Id", "negated": "bool" }],
                    "rules": [{
                        "id": "string Id (unique)",
                        "strength": "'strict' | 'defeasible' | 'defeater'",
                        "antecedents": [{ "atom": "string Id", "negated": "bool" }],
                        "consequent": { "atom": "string Id", "negated": "bool" }
                    }],
                    "superiorities": [{ "superior": "rule Id", "inferior": "rule Id" }]
                }
            },
            "mode=compare": {
                "mode": "compare",
                "space_id": "optional string Id",
                "facts": [{ "atom": "string Id", "negated": "bool" }],
                "left_theory": {
                    "rules": ["DefeasibleRule"],
                    "superiorities": [{ "superior": "rule Id", "inferior": "rule Id" }]
                },
                "right_theory": {
                    "rules": ["DefeasibleRule"],
                    "superiorities": [{ "superior": "rule Id", "inferior": "rule Id" }]
                },
                "options": "optional ArgumentationOptions"
            }
        },
        "example_input": {
            "mode": "defeasible",
            "theory": {
                "facts": [{ "atom": "bird", "negated": false }, { "atom": "penguin", "negated": false }],
                "rules": [
                    {
                        "id": "r_bird",
                        "strength": "defeasible",
                        "antecedents": [{ "atom": "bird", "negated": false }],
                        "consequent": { "atom": "flies", "negated": false }
                    },
                    {
                        "id": "r_penguin",
                        "strength": "defeasible",
                        "antecedents": [{ "atom": "penguin", "negated": false }],
                        "consequent": { "atom": "flies", "negated": true }
                    }
                ],
                "superiorities": [{ "superior": "r_penguin", "inferior": "r_bird" }]
            }
        }
    })
}

fn schema_ontology() -> Value {
    json!({
        "primitive": "ontology",
        "description": "Polynomial-time EL_bot description logic classifier detecting unsatisfiable concepts, ABox conflicts, and minimal justification axiom sets.",
        "modes": ["classify"],
        "notes": [
            "All axiom and assertion IDs must be unique across tbox and abox.",
            "Pass --compact to omit result.subsumptions and result.individual_types (recorded in information_loss).",
            "Every TBoxAxiomKind and ABoxAssertion variant is externally tagged snake_case."
        ],
        "input_schema": {
            "ontology": {
                "space_id": "optional string Id",
                "tbox": [{ "id": "string Id", "kind": "TBoxAxiomKind" }],
                "abox": ["ABoxAssertion"]
            },
            "tbox_axiom_kinds": {
                "sub_class_of": { "sub_class_of": { "sub": "Id", "sup": "Id" } },
                "conjunction_sub_class_of": { "conjunction_sub_class_of": { "left": "Id", "right": "Id", "sup": "Id" } },
                "sub_class_of_exists": { "sub_class_of_exists": { "sub": "Id", "role": "Id", "filler": "Id" } },
                "exists_sub_class_of": { "exists_sub_class_of": { "role": "Id", "filler": "Id", "sup": "Id" } },
                "role_inclusion": { "role_inclusion": { "sub_role": "Id", "sup_role": "Id" } },
                "disjoint": { "disjoint": { "left": "Id", "right": "Id" } }
            },
            "abox_assertions": {
                "concept_assertion": { "concept_assertion": { "id": "Id", "individual": "Id", "concept": "Id" } },
                "role_assertion": { "role_assertion": { "id": "Id", "role": "Id", "subject": "Id", "object": "Id" } }
            },
            "options": { "max_steps": "usize (default 100000)" }
        },
        "example_input": {
            "ontology": {
                "tbox": [
                    { "id": "a1", "kind": { "sub_class_of": { "sub": "dog", "sup": "mammal" } } },
                    { "id": "a2", "kind": { "disjoint": { "left": "mammal", "right": "reptile" } } }
                ],
                "abox": [
                    { "concept_assertion": { "id": "f1", "individual": "fido", "concept": "dog" } }
                ]
            }
        }
    })
}

fn schema_deontic() -> Value {
    json!({
        "primitive": "deontic",
        "description": "Checks conditional O/P/F normative conflicts (preserving P(a) & P(~a)) and applies entrenchment/version-ordered AGM belief revision.",
        "modes": ["check", "revise"],
        "notes": [
            "DeonticModality: 'obligation' | 'permission' | 'prohibition'.",
            "Field naming note: 'check' uses target:{action,negated}, effective_version, and context.supersedes_lower_versions; 'revise' uses proposition, negated, version, and top-level supersedes_lower_versions.",
            "When context.supersedes_lower_entrenchment is true (default), strictly higher entrenchment supersedes lower conflicting norms regardless of supersedes_lower_versions (reason: 'higher_entrenchment').",
            "When context.supersedes_lower_entrenchment is false, cross-entrenchment conflicts remain active and reported; supersedes_lower_versions only applies between norms with equal entrenchment (reason: 'newer_version').",
            "result.superseded_reasons maps each superseded norm ID to { winner_norm_id, reason } and is omitted when empty.",
            "All RevisionOperation variants (expand, contract, revise) are externally tagged snake_case."
        ],
        "input_schema": {
            "mode=check": {
                "mode": "check",
                "norms": [{
                    "id": "Id", "scope": "Id", "conditions": ["Id"],
                    "modality": "'obligation' | 'permission' | 'prohibition'",
                    "target": { "action": "Id", "negated": "bool" },
                    "entrenchment": "u32", "effective_version": "u64"
                }],
                "context": {
                    "active_conditions": ["Id"],
                    "violated_norm_ids": ["Id"],
                    "supersedes_lower_versions": "optional bool (default false)",
                    "supersedes_lower_entrenchment": "optional bool (default true)"
                }
            },
            "mode=revise": {
                "mode": "revise",
                "base": { "items": [{ "id": "Id", "proposition": "Id", "negated": "bool", "entrenchment": "u32", "version": "u64" }] },
                "operation_variants": {
                    "expand": { "expand": { "id": "Id", "proposition": "Id", "negated": "bool", "entrenchment": "u32", "version": "u64" } },
                    "contract": { "contract": { "proposition": "Id", "negated": "bool" } },
                    "revise": { "revise": { "id": "Id", "proposition": "Id", "negated": "bool", "entrenchment": "u32", "version": "u64" } }
                },
                "supersedes_lower_versions": "optional bool (default true)"
            }
        },
        "example_input": {
            "mode": "check",
            "norms": [
                {
                    "id": "n1", "scope": "service", "conditions": ["eu"],
                    "modality": "permission", "target": { "action": "export_csv", "negated": false },
                    "entrenchment": 1, "effective_version": 1
                },
                {
                    "id": "n2", "scope": "service", "conditions": ["eu"],
                    "modality": "permission", "target": { "action": "export_csv", "negated": true },
                    "entrenchment": 1, "effective_version": 1
                }
            ],
            "context": { "active_conditions": ["eu"], "supersedes_lower_versions": false }
        }
    })
}

fn schema_constraint() -> Value {
    json!({
        "primitive": "constraint",
        "description": "Exact integer difference constraints (lhs - rhs <= upper_bound), AC-3 interval CSP with exclusions, and Allen 13-relation PC-2 temporal algebra.",
        "modes": ["difference", "interval", "allen"],
        "notes": [
            "For 'difference': encode `a >= b + 10` as `b - a <= -10` (lhs='b', rhs='a', upper_bound=-10).",
            "For 'allen': pass relation names such as ['before', 'meets']. Pass --compact to omit result.tightened.",
            "AllenBase names: before, after, meets, met_by, overlaps, overlapped_by, starts, started_by, during, contains, finishes, finished_by, equals."
        ],
        "input_schema": {
            "mode=difference": {
                "mode": "difference",
                "system": {
                    "constraints": [{ "id": "Id", "lhs": "Id", "rhs": "Id", "upper_bound": "i64" }]
                }
            },
            "mode=interval": {
                "mode": "interval",
                "problem": {
                    "domains": { "var_id": { "lo": "[i64, 'closed'|'open']?", "hi": "[i64, 'closed'|'open']?", "excluded": ["i64"] } },
                    "constraints": [{ "id": "Id", "lhs": "Id", "op": "'eq'|'ne'|'lt'|'le'|'gt'|'ge'", "rhs": "Id" }]
                }
            },
            "mode=allen": {
                "mode": "allen",
                "network": {
                    "intervals": ["Id"],
                    "edges": [{ "id": "Id", "from": "Id", "to": "Id", "relations": ["AllenBase"] }]
                }
            }
        },
        "example_input": {
            "mode": "difference",
            "system": {
                "constraints": [
                    { "id": "c1", "lhs": "b", "rhs": "a", "upper_bound": 5 },
                    { "id": "c2", "lhs": "a", "rhs": "b", "upper_bound": -2 }
                ]
            }
        }
    })
}

fn schema_voi() -> Value {
    json!({
        "primitive": "voi",
        "description": "Ranks candidate observation actions / clarifying questions by multi-claim expected uncertainty reduction minus shared cost.",
        "modes": ["multi_claim"],
        "notes": [
            "Confidence values must be in [0.0, 1.0]. posterior_confidence drives current_uncertainty.",
            "expected_evidence_kind is optional (defaults to 'observation').",
            "Multi-claim actions charge shared cost once in result.aggregate_action_scores; per-claim claim_reports show unallocated full bundle cost.",
            "Pass --compact to omit result.claim_reports (significantly smaller JSON, recorded in information_loss)."
        ],
        "input_schema": {
            "claims": [{
                "claim_id": "Id",
                "prior_confidence": "f64 [0..1]",
                "posterior_confidence": "f64 [0..1]",
                "uncertainty_measure": "'binary_entropy' | 'decision_threshold_distance'"
            }],
            "actions": [{
                "id": "Id",
                "target_claim_ids": ["Id"],
                "expected_evidence_kind": "optional string (default 'observation')",
                "estimated_cost": "f64 >= 0",
                "expected_posterior_confidence": "optional f64 [0..1]"
            }],
            "options": {
                "cost_normalizer": "f64 > 0 (default 1.0)",
                "cost_budget": "optional f64 >= 0",
                "decision_threshold": "f64 [0..1] (default 0.5)",
                "max_recommended_actions": "optional usize"
            }
        },
        "example_input": {
            "claims": [
                { "claim_id": "c1", "prior_confidence": 0.5, "posterior_confidence": 0.5, "uncertainty_measure": "binary_entropy" }
            ],
            "actions": [
                {
                    "id": "q1",
                    "target_claim_ids": ["c1"],
                    "estimated_cost": 0.1,
                    "expected_posterior_confidence": 0.95
                }
            ]
        }
    })
}
