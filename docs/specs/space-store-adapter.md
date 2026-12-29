# Space Storage Adapter & SQLite Backend Specification

## Goals

Provide a domain-neutral persistence boundary so HigherGraphen structural
traversal, graph analytics, and reasoning engines operate directly over both
in-memory and persistent stores without full-graph RAM materialization or
consumer-specific vocabulary.

## Traits (`higher-graphen-structure::space::adapter`)

- **`SpaceReader`**:
  - Point lookups: `get_space`, `get_cell`, `get_incidence`, `get_complex`
  - Listings & selectors: `list_spaces`, `query_cells_view`,
    `query_incidences_view`, `list_cells_in_space`, `list_incidences_in_space`,
    `list_complexes_in_space`, `count_cells_in_space`
  - Indexed adjacency: `incident_edges(space_id, cell_id, direction, relation_types)`
    and `incident_edges_batch(space_id, cell_ids, direction, relation_types)`
    respecting both `Directed` and `Undirected` orientations and returning
    results sorted deterministically by `incidence.id`
  - Snapshot export: `export_snapshot`
- **`SpaceWriter: SpaceReader`**:
  - `create_space`, `apply_space_patch`, and default `build_replace_origin_patch`

`InMemorySpaceStore` implements both traits and preserves all existing method
signatures.

## Generic Engines

- `higher_graphen_structure::space::{reachable_in, walk_paths_in, find_simple_cycles_in, matches_path_pattern_in, analyze_graph_in, analyze_subgraph_in}`
- `higher_graphen_projection::project_budgeted_in`
- `higher_graphen_reasoning::model_checking::ModelChecker<'a, S: SpaceReader + ?Sized = InMemorySpaceStore>`
  and free functions (`check_model`, `check_required_event`,
  `check_always_before`, `check_dead_ends`, `check_temporal_property`)

## SQLite Adapter (`higher-graphen-store-sqlite`)

- All HigherGraphen tables are prefixed `hg_` (`hg_meta`, `hg_spaces`, `hg_uris`,
  `hg_cells`, `hg_cell_contexts`, `hg_cell_boundaries`, `hg_incidences`,
  `hg_complexes`, `hg_complex_cells`, `hg_complex_incidences`,
  `hg_accepted_resolutions`, `hg_resolution_history`, `hg_evidence`,
  `hg_evidence_history`, `hg_mat_views`, `hg_mat_reach`, `hg_morphisms`,
  `hg_sessions`, `hg_session_snapshots`, `hg_session_reviews`) so downstream
  applications can co-locate sidecar tables in the same database file.
- Schema evolution:
  - **Schema v3**: internal integer surrogate keys (`space_pk`, `cell_pk`,
    `uri_pk`, `from_pk`, `to_pk`) with partial indexes on optional
    `uri_pk`/`label`/`undirected` columns, eliminating repeated text-ID storage
    in `hg_incidences` and its covering indexes while keeping all public `Id`
    APIs unchanged. Schema v1/v2 databases migrate automatically inside the
    initialization `IMMEDIATE` transaction (`schema_migrate.rs`), and cold-open
    WAL setup retries bounded `SQLITE_BUSY`/`SQLITE_LOCKED` contention.
  - **Schema v4**: adds `hg_evidence` ledger and persistent DBSP
    `hg_mat_views` / `hg_mat_reach`.
  - **Schema v5**: adds priority/bounded reachability columns on
    `hg_mat_views` / `hg_mat_reach` and persistent `hg_morphisms`.
  - **Schema v6**: adds `hg_mat_views.exclude_target_cell_types_json`.
  - **Schema v7**:
    - **Forward-version fail-closed guard**: `initialize_schema` parses
      `hg_meta.hg_sqlite_schema_version` as `u32` and rejects any database newer
      than the binary's supported version (or unparseable version strings) before
      changing journal mode or executing DDL.
    - **Versioned session DDL**: promotes `hg_sessions`,
      `hg_session_snapshots`, and `hg_session_reviews` into `DDL_SQL` with PK,
      `FOREIGN KEY ... ON DELETE CASCADE`, `CHECK` constraints
      (`seq >= 1`, `decision IN ('accepted', 'rejected', 'rolled_back')`), and
      `idx_hg_session_reviews_branch`, removing lazy `CREATE TABLE IF NOT EXISTS`
      from read and write session methods. Legacy `hg_session_reviews` tables
      without `review_seq` are rebuilt in-place during v6 → v7 migration.
    - **Atomic sessions & CAS**: `session_create`, `session_update_branch`,
      `session_append_snapshot`, `session_append_snapshot_cas`,
      `session_commit_review`, `session_fork_branch` (collision-rejecting), and
      `session_rollback_to` (appending a compensating `'rolled_back'` audit row)
      execute inside `BEGIN IMMEDIATE` (or a nested savepoint when already in a
      transaction) via `tx_guard.rs`.
    - **Append-only ledger audit history**: adds `hg_resolution_history` and
      `hg_evidence_history` with `FOREIGN KEY(space_id) REFERENCES hg_spaces(space_id)`
      and `event_kind IN ('upsert', 'remove', 'migrated')`. Every upsert/remove
      appends a history row atomically (including shared `&self`
      `SqliteSpaceStore::upsert_evidence`), and v6 → v7 migration backfills
      pre-existing ledger rows with `'migrated'`. Exposed via
      `list_resolution_history` and `list_evidence_history` on both
      `SqliteSpaceStore` and `SqliteSpaceTx`.
- Legacy schema version `2` introduced:
  - `hg_cells.source_kind` and `hg_incidences.source_kind` allow standard
    `Provenance` records to store `provenance_json = NULL` and reconstruct
    losslessly, while extended `Provenance` and legacy v1 rows decode from
    `provenance_json`.
  - `hg_spaces.has_undirected` tracks whether any undirected incidence exists in
    a space (backfilled on migration and maintained across upserts, orientation
    flips, removals, cascade deletes, clears, and savepoint rollbacks) so
    `incident_edges` and chunked `incident_edges_batch` queries skip the `UNION`
    undirected branch on directed-only spaces.
  - `hg_accepted_resolutions` provides a domain-neutral persistent ledger
    keyed by `(space_id, resolution_key)` exposed via `AcceptedResolution` CRUD
    methods on `SqliteSpaceStore` and `SqliteSpaceTx`.
- `SqliteSpaceStore::with_transaction` uses `TransactionBehavior::Immediate`
  (`BEGIN IMMEDIATE`) with `PRAGMA busy_timeout = 15000` and exposes
  `SqliteSpaceTx::connection()` so graph patches, accepted resolutions, and
  downstream sidecar rows commit atomically in one ACID transaction without
  read-then-write `SQLITE_BUSY` upgrade races; individual `apply_space_patch`
  calls use SQLite savepoints.
- `SqliteSpaceStore::open` takes a zero-write read-only fast path whenever
  `hg_meta.hg_sqlite_schema_version` already matches the current schema version
  (no DDL, no `PRAGMA journal_mode` write, no write lock); initialization and
  legacy migration run only when needed inside an `IMMEDIATE` transaction with
  a double-checked schema version guard (after switching to WAL outside the
  transaction if not already in `wal` or `memory` mode).
- `incident_edges` and `incident_edges_batch` use indexed queries over
  `idx_hg_inc_from (space_id, from_cell_id, relation_type, inc_id)` and
  `idx_hg_inc_to (space_id, to_cell_id, relation_type, inc_id)` (with `UNION`
  when undirected incidences exist or `Direction::Both` is requested).
- `vacuum_into` writes a WAL-safe snapshot via temporary file + `VACUUM INTO` +
  atomic rename.
- Formal safety/atomicity model: `docs/specs/xiryu/sqlite_space_adapter.xry`.
