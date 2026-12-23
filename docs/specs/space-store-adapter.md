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
    respecting both `Directed` and `Undirected` orientations and returning
    results sorted deterministically by `incidence.id`
  - Snapshot export: `export_snapshot`
- **`SpaceWriter: SpaceReader`**:
  - `create_space`, `apply_space_patch`, and default `build_replace_origin_patch`

`InMemorySpaceStore` implements both traits and preserves all existing method
signatures.

## Generic Engines

- `higher_graphen_structure::space::{reachable_in, walk_paths_in, find_simple_cycles_in, matches_path_pattern_in, analyze_graph_in}`
- `higher_graphen_reasoning::model_checking::ModelChecker<'a, S: SpaceReader + ?Sized = InMemorySpaceStore>`
  and free functions (`check_model`, `check_required_event`,
  `check_always_before`, `check_dead_ends`, `check_temporal_property`)

## SQLite Adapter (`higher-graphen-store-sqlite`)

- All HigherGraphen tables are prefixed `hg_` (`hg_meta`, `hg_spaces`,
  `hg_cells`, `hg_cell_contexts`, `hg_cell_boundaries`, `hg_incidences`,
  `hg_complexes`, `hg_complex_cells`, `hg_complex_incidences`) so downstream
  applications can co-locate sidecar tables in the same database file.
- `SqliteSpaceStore::with_transaction` exposes `SqliteSpaceTx::connection()` so
  graph patches and downstream sidecar rows commit atomically in one ACID
  transaction; individual `apply_space_patch` calls use SQLite savepoints.
- `incident_edges` uses indexed `UNION` queries over
  `idx_hg_inc_from (space_id, from_cell_id, relation_type, inc_id)` and
  `idx_hg_inc_to (space_id, to_cell_id, relation_type, inc_id)`.
- `vacuum_into` writes a WAL-safe snapshot via temporary file + `VACUUM INTO` +
  atomic rename.
- Formal safety/atomicity model: `docs/specs/xiryu/sqlite_space_adapter.xry`.
