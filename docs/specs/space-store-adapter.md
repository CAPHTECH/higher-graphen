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
  `hg_accepted_resolutions`) so downstream applications can co-locate sidecar
  tables in the same database file.
- Schema version `3` uses internal integer surrogate keys (`space_pk`,
  `cell_pk`, `uri_pk`, `from_pk`, `to_pk`) with partial indexes on optional
  `uri_pk`/`label`/`undirected` columns, eliminating repeated text-ID storage
  in `hg_incidences` and its covering indexes while keeping all public `Id`
  APIs unchanged. Schema v1/v2 databases migrate automatically inside the
  initialization `IMMEDIATE` transaction (`schema_migrate.rs`), and cold-open
  WAL setup retries bounded `SQLITE_BUSY`/`SQLITE_LOCKED` contention.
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
