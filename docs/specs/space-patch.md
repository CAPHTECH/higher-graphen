# SpacePatch, Query, and Snapshot Specification

## Purpose

Provide domain-neutral atomic batch updates, provenance-aware queries, an
origin-replacement patch builder, and validated snapshot round-tripping in
`higher-graphen-structure::space` so downstream tools (such as `codegraphen`)
can perform incremental synchronization without introducing domain concepts
into HigherGraphen.

## Architecture (Pattern A core + Pattern B helper)

- **Pattern A (Core engine)**: `InMemorySpaceStore::apply_patch(SpacePatch)`
  applies `UpsertCell`, `RemoveCell`, `UpsertIncidence`, `RemoveIncidence`,
  `UpsertComplex`, and `RemoveComplex` atomically on a staged copy of the store.
  Any failure leaves the store untouched.
- **Pattern B (Convenience helper)**:
  `InMemorySpaceStore::build_replace_by_source_uri_patch(...)` inspects existing
  elements in a space matching a `SourceRef.uri` and compiles a deterministic
  `SpacePatch` (removals of dropped incidences -> cell upserts sorted by
  dimension -> removals of dropped cells in reverse dimension order ->
  incidence upserts). The store executes the generated patch via `apply_patch`.

## Public Surface (`higher_graphen_structure::space`)

- `DanglingPolicy`: `Reject` (default) | `Cascade` (recursively removes
  higher-dimensional cofaces whose boundary contains the removed cell,
  dependent incidences, and complex memberships while recomputing
  `max_dimension`).
- `SpacePatchOp`: tagged `op` (`upsert_cell`, `remove_cell`, `upsert_incidence`,
  `remove_incidence`, `upsert_complex`, `remove_complex`).
- `SpacePatch`: `space_id`, `dangling_policy`, `operations`.
- `SpacePatchReceipt`: sorted `added_*`, `updated_*`, `removed_*` ID lists for
  cells, incidences, and complexes, plus `changed_cell_ids()` compatible with
  `higher_graphen_reasoning::invariant::CheckInput::changed_cells`.
- `CellQuery::with_source_uri(uri)` and `IncidenceQuery` (`space_id`,
  `from_cell_id`, `to_cell_id`, `relation_type`, `source_uri`).
- `SpaceSnapshot`: `spaces`, `cells`, `incidences`, `complexes`, with
  `InMemorySpaceStore::snapshot(&self)` and
  `InMemorySpaceStore::from_snapshot(SpaceSnapshot)` replaying all insertion
  validations.

## Invariants & Atomic Guarantees

Every committed patch preserves:
1. All stored elements belong to `patch.space_id` (wrong-space or missing
   removal IDs fail the entire patch).
2. No dangling incidence endpoints (`from_cell_id` and `to_cell_id` exist in
   the same space).
3. Boundary/coboundary inverse symmetry and strict dimension ordering
   (`boundary.dimension < cell.dimension < coboundary.dimension`).
4. Complex membership references existing cells and incidences in the same
   space, both endpoints of every complex incidence are in the complex, and
   `max_dimension` is recomputed across remaining cells.

## Formal Verification (`xiryu`)

Model: [`docs/specs/xiryu/space_patch.xry`](xiryu/space_patch.xry) (`mode induction`, `steps 1`).

- **Check**: `VERIFIED` (exit 0) — `INFINITE-STEP VERIFIED (k-Induction)`
- **Scope**: `unbounded: every reachable state (k-induction, k=2, kernel-certified)`
- **Unmodeled**: `anything not declared in the spec, rule/assume are assumed, not checked`
- **Structure (`xiryu structure`)**: `PASS` (exit 0)
  - `coverage: COVERED (1-state DRAT-certified); 0 reachable deadlocks (117 state(s) explored)`
  - `idempotence: ALL IDEMPOTENT (stutter=6, dedup_guarded=7, non_idempotent=0)`
  - `scc`: 19 SCCs, 1 bottom SCC (49 states after leaving `init_st`; `last_outcome` never returns to `init_st`)
- **Meta (`xiryu meta`)**: exit 1 with 6 `PASS (caught)`, 1 `UNDECIDED` (`remove_a_reject_ok` guard drop), and 2 `WARN` (`remove_a_reject_fail` and `remove_a_cascade` guard drops, which remain safe because rolling back or cascading when `c_a` is absent preserves all invariants).
