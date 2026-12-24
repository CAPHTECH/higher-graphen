//! SQLite DDL schema initialization and pragmas for `higher-graphen-store-sqlite`.

use crate::codec::sql_err;
use higher_graphen_core::Result;
use rusqlite::{params, Connection};

/// Current `hg_*` SQLite adapter schema version stored in `hg_meta`.
pub const SQLITE_SCHEMA_VERSION: &str = "1";

const SCHEMA_SQL: &str = "
PRAGMA busy_timeout = 5000;
PRAGMA journal_mode = WAL;
PRAGMA synchronous = NORMAL;
PRAGMA foreign_keys = ON;

CREATE TABLE IF NOT EXISTS hg_meta (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS hg_spaces (
    space_id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    description TEXT,
    space_only_contexts_json TEXT NOT NULL DEFAULT '[]'
);

CREATE TABLE IF NOT EXISTS hg_cells (
    cell_id TEXT PRIMARY KEY,
    space_id TEXT NOT NULL,
    dimension INTEGER NOT NULL,
    cell_type TEXT NOT NULL,
    label TEXT,
    source_uri TEXT,
    source_local_id TEXT,
    confidence REAL,
    provenance_json TEXT,
    boundary_json TEXT NOT NULL,
    coboundary_json TEXT NOT NULL,
    contexts_json TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_hg_cells_space ON hg_cells(space_id);
CREATE INDEX IF NOT EXISTS idx_hg_cells_space_type ON hg_cells(space_id, cell_type);
CREATE INDEX IF NOT EXISTS idx_hg_cells_space_dim ON hg_cells(space_id, dimension);
CREATE INDEX IF NOT EXISTS idx_hg_cells_space_uri ON hg_cells(space_id, source_uri);
CREATE INDEX IF NOT EXISTS idx_hg_cells_space_label ON hg_cells(space_id, label);

CREATE TABLE IF NOT EXISTS hg_cell_contexts (
    space_id TEXT NOT NULL,
    cell_id TEXT NOT NULL,
    context_id TEXT NOT NULL,
    PRIMARY KEY (cell_id, context_id)
);
CREATE INDEX IF NOT EXISTS idx_hg_cell_ctx_space ON hg_cell_contexts(space_id, context_id);

CREATE TABLE IF NOT EXISTS hg_cell_boundaries (
    space_id TEXT NOT NULL,
    cell_id TEXT NOT NULL,
    boundary_cell_id TEXT NOT NULL,
    PRIMARY KEY (cell_id, boundary_cell_id)
);
CREATE INDEX IF NOT EXISTS idx_hg_cell_bnd_target ON hg_cell_boundaries(space_id, boundary_cell_id);

CREATE TABLE IF NOT EXISTS hg_incidences (
    inc_id TEXT PRIMARY KEY,
    space_id TEXT NOT NULL,
    from_cell_id TEXT NOT NULL,
    to_cell_id TEXT NOT NULL,
    relation_type TEXT NOT NULL,
    orientation TEXT NOT NULL,
    weight REAL,
    source_uri TEXT,
    source_local_id TEXT,
    confidence REAL,
    provenance_json TEXT
);
CREATE INDEX IF NOT EXISTS idx_hg_inc_from ON hg_incidences(space_id, from_cell_id, relation_type, inc_id);
CREATE INDEX IF NOT EXISTS idx_hg_inc_to ON hg_incidences(space_id, to_cell_id, relation_type, inc_id);
CREATE INDEX IF NOT EXISTS idx_hg_inc_space_rel ON hg_incidences(space_id, relation_type, inc_id);
CREATE INDEX IF NOT EXISTS idx_hg_inc_space_uri ON hg_incidences(space_id, source_uri);
CREATE INDEX IF NOT EXISTS idx_hg_inc_space_orient ON hg_incidences(space_id, orientation);

CREATE TABLE IF NOT EXISTS hg_complexes (
    complex_id TEXT PRIMARY KEY,
    space_id TEXT NOT NULL,
    name TEXT NOT NULL,
    complex_type_json TEXT NOT NULL,
    max_dimension INTEGER NOT NULL,
    cell_ids_json TEXT NOT NULL,
    incidence_ids_json TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_hg_cx_space ON hg_complexes(space_id);

CREATE TABLE IF NOT EXISTS hg_complex_cells (
    space_id TEXT NOT NULL,
    complex_id TEXT NOT NULL,
    cell_id TEXT NOT NULL,
    PRIMARY KEY (complex_id, cell_id)
);
CREATE INDEX IF NOT EXISTS idx_hg_cx_cells_member ON hg_complex_cells(space_id, cell_id);

CREATE TABLE IF NOT EXISTS hg_complex_incidences (
    space_id TEXT NOT NULL,
    complex_id TEXT NOT NULL,
    inc_id TEXT NOT NULL,
    PRIMARY KEY (complex_id, inc_id)
);
CREATE INDEX IF NOT EXISTS idx_hg_cx_incs_member ON hg_complex_incidences(space_id, inc_id);
";

pub(crate) fn initialize_schema(conn: &Connection) -> Result<()> {
    conn.execute_batch(SCHEMA_SQL)
        .map_err(|err| sql_err("initialize_schema", err))?;
    conn.execute(
        "INSERT INTO hg_meta (key, value) VALUES ('hg_sqlite_schema_version', ?1)
         ON CONFLICT(key) DO NOTHING",
        params![SQLITE_SCHEMA_VERSION],
    )
    .map_err(|err| sql_err("set_schema_version", err))?;
    Ok(())
}
