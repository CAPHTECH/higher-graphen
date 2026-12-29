# Release Notes

## v0.21.0

Release scope:

- Minor release aligning all 9 publishable HigherGraphen workspace crates at
  `0.21.0`. Zero new external dependencies.
- Published via Git tag `v0.21.0` and GitHub Release with prebuilt binaries
  (4 platforms + `SHA256SUMS.txt`). `crates.io` publication is out of scope for
  this release.

Highlights:

- **SQLite Schema v7 safety hardening & append-only audit histories (PR #55)**:
  - **Forward-version fail-closed guard** (`schema.rs`): rejects database
    schema versions newer than supported (or unparseable) before changing
    journal mode or executing DDL, preventing downward clobbering.
  - **Versioned session DDL & constraints** (`schema.rs`, `schema_migrate.rs`,
    `session.rs`): promotes `hg_sessions`, `hg_session_snapshots`, and
    `hg_session_reviews` into `DDL_SQL` with PK, `FOREIGN KEY ... ON DELETE
    CASCADE`, `CHECK` constraints, and `idx_hg_session_reviews_branch`. Removes
    lazy `CREATE TABLE IF NOT EXISTS` so session reads execute zero DDL even
    under active `BEGIN IMMEDIATE` writers. Legacy `hg_session_reviews` tables
    are rebuilt in-place during v6 → v7 migration (filtering orphan rows).
  - **Atomic sessions & optimistic concurrency (CAS)** (`tx_guard.rs`,
    `store-sqlite/src/session.rs`, `runtime/src/session.rs`): wraps writes in
    `BEGIN IMMEDIATE` (or nested `SAVEPOINT`), adds
    `session_append_snapshot_cas` / `SessionManager::assert_item_cas`, prevents
    concurrent lost updates on `assert_item`, rejects duplicate `branch`
    targets, and records compensating `'rolled_back'` audit rows on rollback.
  - **Append-only ledger audit history** (`resolution.rs`, `evidence.rs`): adds
    `hg_resolution_history` and `hg_evidence_history` with `FOREIGN KEY` to
    `hg_spaces` and v6 → v7 `'migrated'` backfill. Every `upsert` / `remove`
    (including shared `&self` `SqliteSpaceStore::upsert_evidence`) appends
    history atomically. Exposes `ResolutionHistoryEntry`,
    `EvidenceHistoryEntry`, `list_resolution_history`, and
    `list_evidence_history` on `SqliteSpaceStore`, `SqliteSpaceTx`, and
    `SessionManager`.
  - **CLI & MCP exposure** (`highergraphen session`, `hg_session`): adds
    optional `expected_seq` on `assert`, plus `resolution_history` and
    `evidence_history` query ops (keeping MCP at 34 tools).
  - **Specs & formal verification**: updated `docs/specs/space-store-adapter.md`
    and `docs/specs/xiryu/sqlite_space_adapter.xry`; verified via `xiryu check`
    (`VERIFIED`, unbounded k-induction `k=2`), `xiryu refine` against v3
    (`REFINES`), and `xiryu trace check` against real `SqliteSpaceStore`
    execution (`CONFORMS`; tampered negative control rejected with exit 5).
- **Prebuilt release binary pipeline & CI fixes (PR #53, PR #54)**:
  - Added `.github/workflows/release-binaries.yml`, `install.sh`, and
    `cargo-binstall` metadata for Linux (x86_64/aarch64), macOS (arm64,
    `macos-15`), and Windows (x86_64).

## v0.20.0

Release scope:

- Minor release aligning all 9 publishable HigherGraphen workspace crates at
  `0.20.0`. Zero new external dependencies.

Highlights:

- **All 30 mathematical & formal-verification primitives via AI-ready JSON CLI
  (PR #37–#39, #49; issues #27–#32, #43)**:
  - Added `highergraphen catalog`, `highergraphen schema <primitive>` (with
    mode-keyed `input_schema`, `output_schema`, and runnable `example_input`),
    and `highergraphen primitive <name> [--compact]` across all 5 categories
    (`nl_logic`, `geometry_topology`, `algebra_incremental`,
    `verification_graphs`, `evidence_opt`).
  - Unified deduplicated envelope (`highergraphen.primitive.envelope.v1`) and
    self-repairable JSON errors (`highergraphen.primitive.error.v1` with
    `field_path`, `hint`, and `schema_command`).
  - Added `argumentation` `mode=compare` (`DefeasibleComparator` /
    `compare_defeasible_theories`) for dual-theory comparison over shared facts.
- **Token-budgeted `AiAgent` projection (PR #40; issue #33)**:
  - Added `higher-graphen-projection::ai_agent` (`AiAgentActionProjection`,
    `highergraphen.ai_agent.projection.v1`) exposed via `--audience ai_agent
    [--max-tokens <n>] [--max-items <n>]` with severity-ordered witnesses,
    non-silent loss accounting, and strict rejection of pre-accepted candidates.
- **SQLite-backed stateful reasoning sessions (PR #44, #50; issue #34)**:
  - Added `higher-graphen-store-sqlite::session`,
    `higher-graphen-runtime::SessionManager`, and
    `highergraphen session --db <path> --session <id>` supporting `create`,
    `assert`, `branch`, `verify` (including `verify_with_policy` for
    `supersedes_lower_entrenchment`), `ask_voi`, `revise`, `review`, `diff`,
    `rollback`, and `export`.
- **Pure-Rust stdio MCP server (PR #45; issue #35)**:
  - Added `highergraphen mcp` (JSON-RPC 2.0, protocol `2024-11-05`) with zero
    external runtime dependencies, exposing 34 tools (`hg_catalog`, `hg_schema`,
    `hg_session`, `hg_workflow`, 30× `hg_<primitive>`) and 31 resources
    (`highergraphen://catalog`, 30× `highergraphen://schemas/<name>`).
- **Core trust-boundary & reasoning hardening (PR #47, #48, #50, #51; issues #41–#42)**:
  - `Provenance` rejects `SourceKind::Ai` + `ReviewStatus::Accepted` with
    missing or blank `reviewer_id`.
  - `Derivation` adds `PremiseStatusLookup` (`validate_acceptance_with`,
    `compute_premise_review_floor`), `premise_review_floor`, explicit non-empty
    premises validation, and mixed self-circularity rejection.
  - `deontic::check` adds configurable
    `DeonticContext.supersedes_lower_entrenchment` (default `true`) and
    per-loser `superseded_reasons`.
- **Agent Skill, CLI docs, skill bundle & GitHub Pages (PR #26, #46, #51; issue #36)**:
  - Refreshed `skills/highergraphen/SKILL.md`, `docs/cli/highergraphen.md`,
    `integrations/cli-skill-bundle/`, and GitHub Pages (`site/`).

## v0.19.0

Release scope:

- Minor release aligning all 9 publishable HigherGraphen workspace crates at
  `0.19.0`. Zero new external dependencies.

Highlights:

- **Five new natural-language consistency reasoning primitives (PR #23, issues #18–#22)** —
  implemented via strict Boundary-Driven Development (`bodd.toml`, frozen
  `mod.rs`/`spec.rs`/`conformance.rs`, parallel fresh-context Phase B
  implementers, Phase C composition tests) and independently audited across 5
  Codex review rounds (`VERDICT: APPROVE`, zero CRITICAL/HIGH/MEDIUM):
  - `higher-graphen-reasoning::argumentation` (#18): Dung Abstract
    Argumentation (Grounded, Admissible, Complete, Preferred, Stable) with
    ASPIC+/Amgoud–Cayrol defeat semantics and priority-aware Defeasible Logic
    (`Strict`, `Defeasible`, `Defeater`, superiority ordering, entire-cycle
    oscillation ambiguity aggregation).
  - `higher-graphen-reasoning::sat` (#19): deterministic DPLL SAT solver,
    exact deletion-based MUS extraction (with inconclusive `Unknown`
    propagation), and bounded MARCO MCS enumeration (`ReviewStatus::Unreviewed`).
  - `higher-graphen-reasoning::constraint` (#20): translation-invariant exact
    `i64`/`i128` difference constraints with negative-cycle witnesses, exact
    `i64` interval CSP (AC-3 with interior exclusions, implicit extrema, and
    `O(V·E)` strict-order cycle prepass), and Allen's 13-relation Interval
    Algebra (13×13 table verified across all 169 entries, PC-2).
  - `higher-graphen-reasoning::ontology` (#21): polynomial-time $\mathcal{EL}_\bot$
    TBox classifier (CR1–CR6 with existential bottom propagation), ABox
    consistency checking, and deletion-minimized justification witnesses (`None`
    when truncated).
  - `higher-graphen-reasoning::deontic` (#22): conditional Deontic Logic
    (`O`/`P`/`F` with `F(l) ≡ O(¬l)` signed dualities, `P(a) ∧ P(¬a)`
    compatibility, explicit version supersession) and finite
    entrenchment/version-ordered AGM belief revision.
- **Cross-module composition & BoDD manifest**:
  - Added `bodd.toml` and `tests/nl_consistency_composition.rs` verifying all
    five primitives together on a multi-document refund/SLA specification.
- **New example: `examples/skillmap` (PR #17, `publish = false`)**:
  - Zero-new-dependency adaptive CLI learning coach (`skillmap-tutor`)
    combining FCA, exact Bayesian multi-claim VOI (with `net_value <= 0`
    auto-stop), Noisy-AND Bayesian belief updates, Tropical DAG critical path &
    sole-bottleneck detection, and Submodular knapsack review bundling.

## v0.18.0

Release scope:

- Minor release aligning all 9 publishable HigherGraphen workspace crates at
  `0.18.0`. Zero new external dependencies.

Highlights:

- **Six new mathematical primitives (PR #12, issues #6–#11)** — independently
  reviewed across 12 Codex rounds (`APPROVE`, zero CRITICAL/HIGH/MEDIUM):
  - `higher-graphen-structure::space::curvature` (#6): Forman-Ricci curvature on
    weighted/unweighted graphs and 2-complexes (exact Shewchuk `ExactSum`,
    dimensionless Sterbenz ratio, log-domain fallback, single-polygon boundary
    validation) and Ollivier-Ricci curvature over shortest-path metrics.
  - `higher-graphen-structure::topology::transport` (#7): log-domain stabilized
    Sinkhorn optimal transport and `space_wasserstein_distance` over
    `SpaceReader` with overflow-safe Dijkstra and explicit entropic-bias notes.
  - `higher-graphen-reasoning::petri` (#8): resource-sensitive `PetriNet`,
    capacity-safe Karp-Miller coverability, exact `i128` P/T-invariant
    verification and unimodular column-echelon integer kernel bases,
    executable vs symbolic witnesses, and `Obstruction` conversion.
  - `higher-graphen-reasoning::sheaf::diffusion` (#9): real-valued
    `RealCellularSheaf` with streaming Jacobi scaling, damped explicit and CG
    Dirichlet harmonization, conservative Householder QR and all-pinned energy
    lower-bound certifiers (including residual-formation and accumulation
    rounding bounds), and `Obstruction` emission.
  - `higher-graphen-structure::space::tropical` (#10): `MaxPlusWeight`
    (with `checked_mul`), canonical `RationalMean`, exact Karp max-cycle-mean,
    and DAG critical path & S-T bridge bottleneck sensitivity analysis.
  - `higher-graphen-reasoning::game` (#11): N-player normal-form game
    2-complex lift, pure-Rust arbitrary-precision `BigUint`/`BigInt`
    Kronecker-sum ANOVA Laplacian pseudoinverse, exact IEEE-754 ties-to-even
    rounding, exact Nash/best-response cycles, and `Obstruction` emission.
- **Fixes & polish (PR #15, issues #13–#14)**:
  - `higher-graphen-evidence::ledger` (#13): deterministic tie-breaking on
    `(kind, evidence_id, watermarks)` in `select_latest_coverage_snapshots`,
    making `evaluate_assurance` strictly permutation-invariant.
  - `higher-graphen-reasoning::game` (#14): scientific notation for
    cycle-witness `total_gain`, explicit rounded-witness precision docs, exact
    dyadic best-response verifier helper, and 3-strategy exact-epsilon tests.

## v0.17.0

Release scope:

- Minor release aligning all 9 publishable HigherGraphen workspace crates at
  `0.17.0`. Zero new external dependencies.

Highlights:

- `higher-graphen-store-sqlite` (`SQLITE_SCHEMA_VERSION = "6"`):
  - Additive in-place upgrade from Schema v5 (`migrate_to_v6`) adding
    `hg_mat_views.exclude_target_cell_types_json`.
  - `MaterializedReachSpec::exclude_target_cell_types` and
    `with_excluded_target_cell_types`: filters excluded cell types (such as
    `code.unresolved`) inside adjacency loading before bounded BFS traversal so
    excluded stubs never consume `max_visited_per_source` budget and never
    appear in `hg_mat_reach`.
  - `SqliteSpaceStore::upsert_evidence` now accepts `&self` (single atomic
    SQLite upsert statement), allowing downstream callers holding shared
    references to persist evidence records directly into `hg_evidence`.
  - Integration and `proptest` differential rebuild parity tests in
    `tests/v017_features.rs`.
- Formal verification:
  - Added `docs/specs/xiryu/v017_mat_view_type_exclusion.xry`
    (`INFINITE-STEP VERIFIED`, `k-induction`, `kernel-certified`).

## v0.16.0

Release scope:

- Minor release aligning all 9 publishable HigherGraphen workspace crates at
  `0.16.0`. Zero new external dependencies.

Highlights:

- `higher-graphen-evidence`:
  - `ledger`: 3-state watermark freshness with `WatermarkRole`
    (`Required` default, `ContextHint`), `FreshnessState`
    (`Fresh`, `ContextChanged`, `Stale`), `Watermark::context_hint`, and
    `evaluate_record_freshness`. `is_record_fresh` returns `true` only on
    `FreshnessState::Fresh`.
- `higher-graphen-structure`:
  - `space::subgraph_extract`: bounded k-hop subgraph extraction via
    `SubgraphExtractInput`, `SubgraphExtraction`, `ExpandedSubgraph`, and
    `extract_k_hop_store_in`, returning a validated `InMemorySpaceStore` with
    `truncated` and `boundary_cell_ids`.
- `higher-graphen-reasoning`:
  - `correspondence::drift`: functorial drift detection with
    `DriftDirection`, `FunctorialDriftFinding`, `FunctorialDriftReport`, and
    `detect_functorial_drift`, enforcing `ReviewStatus::Unreviewed` on every
    emitted obstruction and excluding `lost_structure` from `UnmappedSource`.
- `higher-graphen-store-sqlite` (`SQLITE_SCHEMA_VERSION = "5"`):
  - Additive in-place upgrade from Schema v4 (`migrate_to_v5`).
  - Priority-aware and bounded materialized reachability views:
    `hg_mat_views.{priority_relation_types_json, source_cell_types_json, max_visited_per_source}`,
    `hg_mat_reach.has_priority`, sorted/deduplicated adjacency lists, and
    `query_materialized_reach_{from,to}_with_priority`.
  - Persistent `hg_morphisms` CRUD (`upsert_morphism`, `remove_morphism`,
    `get_morphism`, `list_morphisms`).
  - Re-exports `WatermarkRole`, `FreshnessState`, and
    `evaluate_record_freshness`.
  - Integration and `proptest` parity tests in `tests/v016_features.rs`.
- Formal verification:
  - Added `docs/specs/xiryu/v016_freshness_drift_matviews.xry`
    (`INFINITE-STEP VERIFIED`, `k-induction`, `kernel-certified`).

## v0.15.0

Release scope:

- Minor release aligning all 9 publishable HigherGraphen workspace crates at
  `0.15.0`. Zero new external dependencies.

Highlights:

- `higher-graphen-evidence`:
  - `ledger`: domain-neutral `LedgerEvidenceRecord`, `Watermark`,
    `EvidenceVerdict`, `VerificationScope`, `AssuranceTier`
    (`Unverified < StaticTested < Executed < BoundedCheck < UnboundedProof`),
    `EvidenceQuery`, `is_record_fresh`, `select_latest_coverage_snapshots`, and
    `evaluate_assurance`.
  - Fail-closed staleness on missing or mismatched watermarks, deterministic
    snapshot tie-breaking (latest `recorded_at`, preferred `kind`, lowest
    `observation_count`), scope-level violation propagation, and
    `ReviewStatus::Unreviewed` preservation by default, backed by `proptest`
    invariant checks.
- `higher-graphen-store-sqlite` (`SQLITE_SCHEMA_VERSION = "4"`):
  - Additive in-place upgrade from Schema v3 preserving all existing tables.
  - Persistent `hg_evidence` ledger APIs (`upsert_evidence`,
    `upsert_evidence_batch`, `remove_evidence`, `remove_evidence_by_kind`,
    `get_evidence`, `list_evidence`, `count_evidence`).
  - Persistent incremental DBSP materialized reachability views
    (`hg_mat_views`, `hg_mat_reach`, `MaterializedReachSpec`) maintained
    atomically inside `SpacePatch`, savepoint rollback, and `clear_space`
    transactions using a shared bounded BFS core, verified with `proptest`
    differential rebuild parity.
- Formal verification:
  - Added `docs/specs/xiryu/assurance_and_mat_views_v015.xry`
    (`INFINITE-STEP VERIFIED`, `k-induction`, `kernel-certified`).

## v0.14.0

Release scope:

- Minor release aligning all 9 publishable HigherGraphen workspace crates at
  `0.14.0`. Zero new external dependencies.

Highlights:

- `higher-graphen-structure`:
  - `space::dbsp`: relational `ZSetRelation<T>`, bilinear `equijoin_delta`, and
    bounded `IncrementalTransitiveClosure` maintaining exact reachability across
    both edge insertions and deletions.
  - `space::egraph`: deterministic Union-Find + congruence-closure `EGraph` and
    `compute_quotient_from_signatures` for structural clone/quotient detection.
  - `topology::dowker`: exact `Z_2` Dowker simplicial complex homology
    (`H_0`, `H_1`, `H_2`) over bipartite `FormalContext` with leaky-ring
    witnesses (`analyze_dowker_complex`).
  - `space::cochange`: temporal commit co-change hypergraph analytics ranking
    hidden non-static coupling pairs by count and PMI, always tagged
    `ReviewStatus::Unreviewed` with association-only caveat.
- `higher-graphen-reasoning`:
  - `sheaf::typed`: non-constant 4-effect `F_2` cellular sheaf cohomology
    (`analyze_typed_effect_sheaf`) checking effect leaks, layer inversions, and
    cross-call lock-order cycles.
- Formal verification:
  - Added `docs/specs/xiryu/math_kernels_v014.xry` (`INFINITE-STEP VERIFIED`).

## v0.13.0

Release scope:

- Minor release aligning all 9 publishable HigherGraphen workspace crates at
  `0.13.0`. Zero new external dependencies; pure `std` deterministic bounded
  mathematical kernels with explicit bounds, losses, and obstructions.

Highlights:

- `higher-graphen-structure`:
  - `space::spectral`: deterministic Anderson-Chung-Lang local push PPR
    (`local_ppr_in`), bounded Conjugate-Gradient Laplacian effective resistance
    (`effective_resistance_in`), and discrete Hodge 1-chain orthogonal
    decomposition (`hodge_decompose_1_chains`: gradient / curl / harmonic).
  - `space::semiring`: closed `Semiring` trait with `TropicalWeight`,
    fixed-point `ConfidenceWeight`, and minimal antichain `WhyProvenance`
    (`solve_semiring_paths_in`).
  - `space::fca`: Formal Concept Analysis via Ganter's NextClosure, Hasse
    covering edges, and exact object/attribute equivalence groups.
  - `space::slicing`: bounded post-dominators, control dependence, backward
    slicing, and noninterference (taint-flow) verification.
  - `space::mdl`: greedy Minimum Description Length graph summarization
    (`supernodes + super-edges + lossless correction edges`).
  - `space::zset`: abelian-group `ZSet<K>`, `SpacePatch::to_zset_delta`, and
    bilinear incremental `IncrementalDegreeView` (exact 2-hop fan-in).
  - `morphism::dpo`: Double-Pushout rewrite applicability/gluing checks
    (`evaluate_dpo_rule_in`) and critical-pair parallel independence analysis
    (`check_parallel_independence`, `dpo_rule_from_patch`).
- `higher-graphen-reasoning`:
  - `optimization`: multi-objective Pareto frontier optimization
    (`solve_pareto_optimization`), bounded branch-and-bound minimum hitting set
    (`solve_minimum_hitting_set`), monotone submodular knapsack + partition
    matroid solver (`solve_submodular_knapsack`), and adaptive batch
    Value-of-Information planner (`plan_batch_voi`).
  - `sheaf`: exact `F_2` cellular sheaf cohomology (`H^0`, `H^1`, frustrated
    cycle witnesses emitted as `Obstruction`s) and continuous sheaf Dirichlet
    energy (`evaluate_sheaf_laplacian_energy`).
- `higher-graphen-projection`:
  - Added optional fixed-point `BudgetedProjectionInput::custom_scores`
    (`with_custom_scores`) for injecting Local PPR / MDL / resistance rankings
    without breaking `Eq` or existing JSON schemas.
- Formal verification:
  - Added `docs/specs/xiryu/math_kernels_v013.xry` covering DPO gluing safety,
    Z-set cancellation balance, and Pareto frontier non-dominance.

## v0.12.0

Release scope:

- Minor release aligning all 9 publishable HigherGraphen workspace crates at
  `0.12.0`. No consumer domain vocabulary.

Highlights:

- `higher-graphen-structure`:
  - Added `SubgraphAnalyticsInput::between_seeds_only` (builder
    `with_between_seeds_only`) backed by `subgraph_st.rs`: restricts two-seed
    induced subgraphs to the exact `forward(s) ∩ backward(t)` path intersection
    within `max_depth` before computing `min_cut_cell_sets`,
    `articulation_cell_ids`, and `bridge_incidence_ids`, preventing unrelated
    fan-out from exhausting `max_cells`.
- `higher-graphen-store-sqlite`:
  - Bumped `SQLITE_SCHEMA_VERSION` to `"3"` with internal integer surrogate
    primary keys (`hg_spaces.space_pk`, `hg_cells.cell_pk`,
    `hg_uris.uri_pk`, `hg_incidences.from_pk`/`to_pk`), partial indexes for
    optional `uri_pk`/`label`/`undirected`, and automatic transactional
    migration from Schema v1/v2 databases (`schema_migrate.rs`).
  - Added bounded retry loops on `SQLITE_BUSY`/`SQLITE_LOCKED` during
    `initialize_schema` and `PRAGMA journal_mode = WAL` so simultaneous
    multi-process cold opens never fail with `set_journal_mode_wal`.

## v0.10.1 (`higher-graphen-store-sqlite`)

Release scope:

- Patch release for `higher-graphen-store-sqlite` (`0.10.1`) hardening
  multi-process / multi-connection SQLite concurrency. Other workspace crates
  remain at `0.10.0`. No consumer domain vocabulary.

Highlights:

- `higher-graphen-store-sqlite`:
  - `SqliteSpaceStore::with_transaction` now begins SQLite transactions with
    `TransactionBehavior::Immediate` (`BEGIN IMMEDIATE`) so read-then-write
    upgrades honor `busy_timeout` instead of failing immediately with
    `SQLITE_BUSY` under contention.
  - Raised default `PRAGMA busy_timeout` from `5000` to `15000` ms.
  - `SqliteSpaceStore::open` now takes a read-only fast path when
    `hg_meta.hg_sqlite_schema_version` already matches schema v2 — performing
    zero DDL and acquiring zero SQLite write locks on initialized databases.
    New or legacy databases double-check the schema version inside an
    `IMMEDIATE` transaction (only running `PRAGMA journal_mode = WAL` when not
    already in `wal` or `memory` mode).
  - Added integration tests (`tests/sqlite_concurrency.rs`) covering 8-thread
    concurrent read-then-write transactions and zero-write `open()` while an
    external writer holds an `IMMEDIATE` lock.

## v0.10.0

Release scope:

- Minor release aligning all 9 publishable HigherGraphen workspace crates at
  `0.10.0`.
- Adds bounded local-only subgraph analytics (`higher-graphen-structure`),
  budgeted hierarchical projection with explicit loss accounting
  (`higher-graphen-projection`), batched frontier adjacency queries across
  traversal and model checking, SQLite schema v2 storage optimizations
  (lossless standard `provenance_json` omission and `has_undirected` fast path),
  and a domain-neutral persistent accepted resolutions ledger in
  `higher-graphen-store-sqlite`. No consumer domain vocabulary. Formal model:
  `docs/specs/xiryu/sqlite_space_adapter.xry` (k-induction verified, structure
  checked).

Highlights:

- `higher-graphen-structure`:
  - Added bounded local-only subgraph analytics (`SubgraphAnalyticsInput`,
    `SubgraphAnalyticsReport`, `analyze_subgraph_in`, and
    `InMemorySpaceStore::analyze_subgraph`) expanding strictly via
    `SpaceReader::incident_edges` with deterministic `max_depth` / `max_cells`
    bounds, truncation frontier reporting, impact cones, dominator candidates,
    boundary cells, and summary cell selection.
  - Added `SpaceReader::incident_edges_batch` (with a backward-compatible
    default implementation) and updated `ReachabilitySearch` to expand BFS
    frontiers layer-by-layer via batched adjacency lookups while preserving
    exact deterministic ordering.
- `higher-graphen-projection`:
  - Added budgeted hierarchical projection (`BudgetedProjectionInput`,
    `BudgetedProjectionEntry`, `BudgetedProjectionReport`,
    `project_budgeted_in`) supporting optional complex and/or seed+depth
    scoping, explicit `item_budget`, deterministic priority ordering, and
    structured loss reporting (`omitted_cell_ids`, `coverage_ratio`,
    `information_loss`, and `ProjectionLossReport` via
    `measure_projection_loss`).
- `higher-graphen-reasoning`:
  - Updated `ModelChecker` BFS search (`Search` and `TemporalSearch`) to use
    `SpaceReader::incident_edges_batch` per frontier layer with exact
    deterministic parity.
- `higher-graphen-store-sqlite`:
  - Upgraded schema to v2 with idempotent migration from v1 databases:
    - Added `source_kind` columns to `hg_cells` and `hg_incidences` so standard
      `Provenance` records omit `provenance_json` (`NULL`) and reconstruct
      losslessly, while extended provenance and legacy v1 rows retain full JSON
      decoding.
    - Added `hg_spaces.has_undirected` (with legacy backfill and full
      maintenance across upserts, flips, removals, cascade deletes, clears, and
      savepoint rollbacks) so directed `incident_edges` and chunked
      `incident_edges_batch` queries skip the `UNION` undirected branch when a
      space has no undirected incidences.
    - Added the domain-neutral `hg_accepted_resolutions` ledger table and
      `AcceptedResolution` CRUD APIs (`upsert_accepted_resolution`,
      `remove_accepted_resolution`, `get_accepted_resolution`,
      `list_accepted_resolutions`) on `SqliteSpaceStore` and `SqliteSpaceTx`.

## v0.9.0

Release scope:

- Minor release for the HigherGraphen Rust workspace at `0.9.0`.
- Adds domain-neutral storage adapter traits (`SpaceReader`, `SpaceWriter`) in
  `higher-graphen-structure`, generalizes traversal, graph analytics, and
  `ModelChecker` over `SpaceReader`, adds `CoreError::StorageFailure`, and
  introduces the persistent WAL-mode SQLite adapter crate
  `higher-graphen-store-sqlite`. No consumer domain vocabulary. Design spec:
  `docs/specs/space-store-adapter.md`. Formal model:
  `docs/specs/xiryu/sqlite_space_adapter.xry` (k-induction verified).

Highlights:

- `higher-graphen-core`: added `CoreError::StorageFailure` (`"storage_failure"`)
  and `CoreError::storage_failure(...)`.
- `higher-graphen-structure`: added `SpaceReader`, `SpaceWriter`,
  `build_replace_origin_patch_from_reader`, `incidence_matches_traversal`,
  `reachable_in`, `walk_paths_in`, `find_simple_cycles_in`,
  `matches_path_pattern_in`, and `analyze_graph_in`. Existing
  `InMemorySpaceStore` APIs remain backward compatible and implement both traits.
- `higher-graphen-reasoning`: generalized `ModelChecker<'a, S: SpaceReader + ?Sized = InMemorySpaceStore>`
  and helper functions (`check_model`, `check_required_event`,
  `check_always_before`, `check_dead_ends`, `check_temporal_property`) to query
  indexed `incident_edges` directly instead of scanning all space incidences.
- `higher-graphen-store-sqlite`: new crate providing `SqliteSpaceStore` and
  `SqliteSpaceTx` with `hg_*` tables, indexed `SpaceReader` queries, savepoint-backed
  atomic `SpacePatch` execution with exact `SpacePatchReceipt` parity,
  co-located application sidecar table transactions via `with_transaction`,
  `import_snapshot`, and WAL-safe `vacuum_into`.

## v0.8.0

Release scope:

- Minor release for the HigherGraphen Rust workspace at `0.8.0`.
- Adds domain-neutral atomic batch patching, incidence queries, space
  snapshots, and origin-based replacement helpers to `higher-graphen-structure`
  to support incremental graph indexers (such as CodeGraphen). Zero new
  dependencies, no consumer domain vocabulary. Design spec:
  `docs/specs/space-patch.md`. Formal model: `docs/specs/xiryu/space_patch.xry`
  (k-induction verified).

Highlights:

- Atomic space patching: `SpacePatch`, `SpacePatchOp`, `DanglingPolicy`
  (`Reject` default, `Cascade` with recursive coface closure),
  `SpacePatchReceipt` (`changed_cell_ids()`, `is_noop()`), and staged atomic
  `InMemorySpaceStore::apply_patch` with canonical sorted membership lists and
  space-level `context_ids` preservation.
- Query, snapshot, and origin helpers: `IncidenceQuery`, `SpaceSnapshot`,
  `CellQuery::with_source_uri`, `cells_in_space`, `incidences_in_space`,
  `query_incidences`, `snapshot`, `from_snapshot`, and
  `build_replace_by_source_uri_patch`.
- Performance and compatibility: removed redundant $O(N^2)$ uniqueness scans on
  already-verified absent inserts in `space/store.rs`, and resolved a
  `clippy::map_or_identity` lint in `morphism/helpers.rs` on rustc 1.99.

## v0.7.1

Release scope:

- Patch release for the HigherGraphen Rust workspace at `0.7.1`.
- Three general-purpose primitive improvements over the v0.7.0 advisory
  extensions, requested by AdvisoryGraphen. All additive and deterministic, no
  new dependencies, no consumer domain vocabulary. Design spec:
  `docs/specs/incidence-evaluator-hardening.md`.
- Git tag and GitHub Release are prepared for publication after maintainer
  approval.

Highlights:

- Incidence severity (latent-gap fix): `reasoning::incidence` obstructions no
  longer hardcode `Severity::Medium`. `IncidenceRelation::with_dangling_severity`
  / `with_context_mismatch_severity` and `RequiredRegion::with_severity` let the
  caller declare a finding's severity. Default stays `Medium`.
- Acyclicity parity: `EvaluatorCheck::Acyclicity` now reports every simple cycle
  with edge witnesses (`related_morphism_ids`) and a per-cycle counterexample,
  backed by the existing `InMemorySpaceStore::find_simple_cycles` (the bespoke
  single-cycle DFS is removed). The reported representation changed from the
  single-cycle message to an all-cycles, witnessed form.
- Cross-context policy: `IncidenceRelation::with_cross_context_allowed()`
  suppresses the context-mismatch obstruction for legitimately cross-context
  edges; default unchanged.

## v0.7.0

Release scope:

- Minor release for the HigherGraphen Rust workspace at `0.7.0`.
- Extends the deterministic core's expressiveness for AI-authored,
  incidence-centric, non-numeric advisory domains, in response to downstream
  (AdvisoryGraphen) friction points. All additions stay deterministic, emit
  structured records, preserve provenance/severity/review separation, and never
  promote generated results into accepted facts. Design spec:
  `docs/specs/advisory-domain-extensions.md`.
- Git tag and GitHub Release are prepared for publication after maintainer
  approval.

Highlights:

- Obstruction richness: `CheckResult::to_obstruction` now carries a custom
  obstruction type, counterexample, and required resolution via optional
  `Violation` fields. The built-in `InvariantViolation` / `ConstraintUnsatisfied`
  mapping is preserved when the new fields are unset.
- Projection loss: `measure_projection_loss` natively handles untraced and
  empty attributable output, emitting `SourceTraceMissing` (item-level) without
  conflating it with `UnsupportedLossMetric` (kind-level). `ProjectionEntry` /
  `ProjectionSection` / `ProjectionOutput` constructors accept empty source
  attribution and empty collections.
- Completion taxonomy: `MissingType::Custom` extension mirroring
  `ObstructionType::Custom`, flowing through rule-driven detection and completion
  unchanged. Downstream domains can register custom missing kinds.
- Wire ergonomics: stable `kind()` discriminant accessors on `GluingResult`,
  `DifferenceSeverity`, and `OverlapWitnessKind`, verified against serde output.
- Wire stability: `docs/specs/wire-stability-contract.md` declares the JSON
  compatibility surface; cross-linked from `core-contracts.md`.
- Incidence engine: `reasoning::incidence::IncidenceConsistencyEngine`, a bounded
  deterministic engine over non-numeric incidence views that emits dangling,
  uncovered-region, and context-mismatch obstructions derivable purely from
  explicit input. It constructs no cells, morphisms, or complexes.

Breaking changes:

- `MissingType` is no longer `Copy` (now `Clone`) and gained a `Custom(String)`
  variant with a manual serde implementation. Built-in variants keep their
  existing snake_case wire form; custom values serialize with a `custom:` prefix.

## v0.6.0

Release scope:

- Minor release for the HigherGraphen Rust workspace at `0.6.0`.
- Sharpens the deterministic mathematical core: real finite (co)limit
  constructions, persistence-diagram distance, an abstract-interpretation
  fixpoint, computed projection-loss metrics, typed provenance, and a
  static-analysis compliance refactor.
- Git tag and GitHub Release are prepared for publication after maintainer
  approval.

Highlights:

- Pushout: `construct_explicit_pushout` now materializes the merged finite cell
  complex as a reviewable candidate (replacing the empty shell), with
  gluing-axiom obstructions (incompatible/ambiguous identification, relation
  endpoint conflict).
- Pullback: `construct_explicit_pullback` materializes the fibered product with
  an `incompatible_fiber` obstruction.
- Persistence-diagram distance: exact bottleneck and p-Wasserstein distances in
  deterministic doubled-integer arithmetic, exposed as reviewable structural
  comparison candidates.
- Abstract interpretation: a monotone least-fixpoint engine with widening.
- Projection loss metrics: computed cardinality, collapsed-pair, omitted, and
  ambiguity metrics with review-signal obstructions, hardening the projection
  information-loss contract.
- Gluing: retired the fabricated `complex:glued` identifier
  (`GluingResult::Success.merged_complex` is now optional) and added
  `attempt_structural_gluing`, which returns a genuinely constructed merged
  complex through the new `InMemorySpaceStore::construct_pushout` and
  `construct_pullback` store adapters.
- Typed provenance: a `Reviewed<T, S>` typestate makes candidate-to-accepted
  promotion require an explicit review morphism at compile time, adopted in the
  completion-review acceptance path.
- Consolidated the shared finite-construction scaffolding and refactored the
  workspace to satisfy the static-analysis size and complexity policy with
  behavior preserved (all existing tests unchanged).

Publication decisions:

- Publish a Git tag and GitHub Release for the repository state after maintainer
  approval.
- Crate publication to crates.io is a separate, explicitly-approved step and is
  not performed automatically by this release preparation.

## v0.5.1

Release scope:

- Patch repository release for the provider-neutral CLI skill bundle at
  `0.5.1`.
- Rust workspace crates and CLI packages remain at `0.5.0`; this release does
  not republish crates.io packages.
- Git tag publication is for the repository skill distribution and docs surface.

Highlights:

- Removed duplicated skill copies from `integrations/cli-skill-bundle/skills/`.
- Made root `skills/` the single source of truth for distributed skills.
- Moved `architecture-review` into `skills/architecture-review/SKILL.md`.
- Updated bundle metadata and smoke checks to validate source skill paths
  directly instead of byte-for-byte bundled copies.
- Updated documentation to distinguish distributed skills from repository-local
  `.codex/skills`.

Publication decisions:

- Publish a Git tag for the repository state after maintainer approval.
- Do not create new crates.io package versions for this patch.
- Provider marketplace publication, MCP server publication, and
  provider-specific manifests remain out of scope.

## v0.5.0

Release scope:

- Minor release for the HigherGraphen Rust workspace at `0.5.0`.
- Adds the Correspondence / Overlap workflow as a first-class, reviewable
  structure surface.
- Git tag and GitHub Release are prepared for repository publication after
  maintainer approval.

Highlights:

- Added `CorrespondenceCell`, `OverlapWitness`, `DifferenceWitness`, and
  `GluingAttempt` core contracts with validation invariants.
- Added deterministic overlap candidate generation for identifiers,
  normalized labels, shared evidence, shared invariants, and typed relation
  triples.
- Added difference extraction for modality, evidence, invariant satisfaction,
  and context mismatches.
- Added deterministic gluing checks that return success, review candidate, or
  failure with obstruction while preserving review boundaries.
- Added human, AI-agent, and audit correspondence projections with explicit
  projection-loss declarations.
- Added bounded semantic candidate generation from supplied `semanticSignals`;
  LLM and embedding signals remain candidates until explicit review.
- Added CLI coverage for overlap candidates, overlap explanation,
  correspondence projection, semantic correspondence review, and gluing checks.
- Updated correspondence documentation, examples, JSON schema fixtures, and
  release static-limit structure.

Publication decisions:

- Publish reusable crates before dependent crates and CLI tools.
- Example workspace packages remain unpublished validation fixtures.
- Durable external publication actions still require explicit maintainer
  approval at release time.

## v0.4.1

Release scope:

- Patch release for the HigherGraphen Rust workspace at `0.4.1`.
- Cargo packages are published to crates.io for reusable crates and CLI tools.
- Git tag and GitHub Release are published for the repository release.

Highlights:

- Expanded graph analytics with strongly connected components, degree-style
  centrality, cut-cell candidates, single-seed dominator candidates, and
  two-seed minimum vertex-cut candidates.
- Expanded bounded model checking with finite exhaustive markers and temporal
  property descriptors, unified temporal dispatch, and state-label query
  helpers.
- Added binary likelihood posterior calculation and multi-claim
  value-of-information scoring.
- Added relation-mapping monotonicity checks and documented the implemented
  mathematics kernel API surface.
- Added batched diagram commutativity checks and mathematical kernel API
  examples.

Publication decisions:

- Publish reusable crates before dependent crates and CLI tools.
- Example workspace packages remain unpublished validation fixtures.

## v0.4.0

Release scope:

- Repository release for the HigherGraphen Rust workspace at `0.4.0`.

Highlights:

- Published the initial `0.4.0` Cargo package surface for reusable crates and CLI tools.

## v0.2.1

Release scope:

- Patch release for the HigherGraphen Rust workspace at `0.2.1`.
- CLI binaries: `casegraphen` and `highergraphen`.
- Provider-neutral CLI skill bundle at `0.5.1`.

Highlights:

- Added plain text version commands for both CLIs: `casegraphen version`, `casegraphen --version`, `highergraphen version`, and `highergraphen --version`.
- Updated CLI usage, documentation, repository skills, and CLI skill bundle metadata so agents can verify installed binary versions before running report workflows.
- Kept report-producing command behavior unchanged; JSON workflow reports still require `--format json`.

Publication decisions:

- Cargo packages are not published to crates.io in this release because workspace packages currently set `publish = false`.
- Provider marketplace publication, MCP server publication, and provider-specific manifests remain out of scope.
- This release publishes a Git tag, GitHub Release, and Darwin arm64 binary artifacts after explicit maintainer approval.

## v0.2.0

Release scope:

- Repository release for the HigherGraphen Rust workspace at `0.2.0`.
- CLI binaries: `casegraphen` and `highergraphen`.
- Provider-neutral CLI skill bundle at `0.5.0`.
- JSON schemas, fixtures, examples, docs, repository-owned skills, public `.casegraphen` traces, license, and commercial boundary.

Highlights:

- Added deterministic PR review target workflows for deriving review inputs from Git changes and recommending structural review targets.
- Added abstract coverage, weighted coverage, topology, and persistent homology concepts to generic `higher-graphen-*` packages for reuse beyond PR review.
- Added structural boundary signals that catch parent module wiring and command dispatch changes during PR review target selection.
- Expanded CaseGraphen topology surfaces, including focused topology and topology diff reports for workflow and native case history.
- Updated docs, skills, schemas, fixtures, and the provider-neutral CLI skill bundle to reflect the current CLI integration surface.

Publication decisions:

- Cargo packages are not published to crates.io in this release because workspace packages currently set `publish = false`.
- Provider marketplace publication, MCP server publication, and provider-specific manifests remain out of scope.
- This release publishes a Git tag, GitHub Release, and Darwin arm64 binary artifacts after explicit maintainer approval.

## v0.1.0

Release scope:

- Repository release for the HigherGraphen Rust workspace at `0.1.0`.
- CLI binaries: `casegraphen` and `highergraphen`.
- Provider-neutral CLI skill bundle at `0.4.0`.
- JSON schemas, fixtures, examples, docs, repository-owned skills, public `.casegraphen` traces, license, and commercial boundary.

Highlights:

- Added higher-order topology and homology summaries for CaseGraphen graph, workflow, and native CaseSpace surfaces.
- Hardened release quality gates with workspace format/check/test/clippy/doc, static limits, CLI report validation, JSON schema contract validation, and CLI skill bundle validation.
- Added CI release-quality workflow.
- Added native CaseGraphen report schemas, workflow operation report schemas, and schema alias coverage.
- Preserved explicit review boundaries: proposal and generated completion flows keep inferred structures unreviewed until an explicit review action.
- Added `release-runner` as a repository-owned skill for release preparation through publication.

Publication decisions:

- Cargo packages are not published to crates.io in this release because workspace packages currently set `publish = false`.
- Provider marketplace publication, MCP server publication, and provider-specific manifests remain out of scope.
- Publishing a Git tag, GitHub Release, or binary artifacts still requires explicit maintainer approval at release time.
