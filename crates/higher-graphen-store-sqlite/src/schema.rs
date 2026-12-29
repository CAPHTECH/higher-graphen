//! SQLite DDL schema initialization, WAL retry, and pragmas for `higher-graphen-store-sqlite`.

use crate::codec::sql_err;
use crate::schema_migrate::{migrate_to_v3, migrate_to_v5, migrate_to_v6, migrate_to_v7};
use higher_graphen_core::{CoreError, Result};
use rusqlite::{params, Connection, ErrorCode, OptionalExtension, TransactionBehavior};
use std::time::Duration;

/// Current `hg_*` SQLite adapter schema version stored in `hg_meta`.
pub const SQLITE_SCHEMA_VERSION: &str = "7";
const SQLITE_SCHEMA_VERSION_NUM: u32 = 7;

const CONNECTION_PRAGMAS_SQL: &str = "
PRAGMA busy_timeout = 15000;
PRAGMA synchronous = NORMAL;
PRAGMA foreign_keys = ON;
";

pub(crate) const DDL_SQL: &str = "
CREATE TABLE IF NOT EXISTS hg_meta (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS hg_spaces (
    space_pk INTEGER PRIMARY KEY AUTOINCREMENT,
    space_id TEXT UNIQUE NOT NULL,
    name TEXT NOT NULL,
    description TEXT,
    space_only_contexts_json TEXT NOT NULL DEFAULT '[]',
    has_undirected INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS hg_uris (
    uri_pk INTEGER PRIMARY KEY AUTOINCREMENT,
    uri TEXT UNIQUE NOT NULL
);

CREATE TABLE IF NOT EXISTS hg_cells (
    cell_pk INTEGER PRIMARY KEY AUTOINCREMENT,
    cell_id TEXT UNIQUE NOT NULL,
    space_pk INTEGER NOT NULL,
    dimension INTEGER NOT NULL,
    cell_type TEXT NOT NULL,
    label TEXT,
    source_kind TEXT,
    uri_pk INTEGER,
    source_local_id TEXT,
    confidence REAL,
    provenance_json TEXT,
    boundary_json TEXT NOT NULL,
    coboundary_json TEXT NOT NULL,
    contexts_json TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_hg_cells_space_type ON hg_cells(space_pk, cell_type);
CREATE INDEX IF NOT EXISTS idx_hg_cells_space_dim ON hg_cells(space_pk, dimension);
CREATE INDEX IF NOT EXISTS idx_hg_cells_space_uri ON hg_cells(space_pk, uri_pk) WHERE uri_pk IS NOT NULL;
CREATE INDEX IF NOT EXISTS idx_hg_cells_space_label ON hg_cells(space_pk, label) WHERE label IS NOT NULL;

CREATE TABLE IF NOT EXISTS hg_cell_contexts (
    space_pk INTEGER NOT NULL,
    cell_pk INTEGER NOT NULL,
    context_id TEXT NOT NULL,
    PRIMARY KEY (cell_pk, context_id)
);
CREATE INDEX IF NOT EXISTS idx_hg_cell_ctx_space ON hg_cell_contexts(space_pk, context_id);

CREATE TABLE IF NOT EXISTS hg_cell_boundaries (
    space_pk INTEGER NOT NULL,
    cell_pk INTEGER NOT NULL,
    boundary_cell_id TEXT NOT NULL,
    PRIMARY KEY (cell_pk, boundary_cell_id)
);
CREATE INDEX IF NOT EXISTS idx_hg_cell_bnd_target ON hg_cell_boundaries(space_pk, boundary_cell_id);

CREATE TABLE IF NOT EXISTS hg_incidences (
    inc_id TEXT PRIMARY KEY,
    space_pk INTEGER NOT NULL,
    from_pk INTEGER NOT NULL,
    to_pk INTEGER NOT NULL,
    relation_type TEXT NOT NULL,
    orientation TEXT NOT NULL,
    weight REAL,
    source_kind TEXT,
    uri_pk INTEGER,
    source_local_id TEXT,
    confidence REAL,
    provenance_json TEXT
);
CREATE INDEX IF NOT EXISTS idx_hg_inc_from ON hg_incidences(space_pk, from_pk, relation_type, inc_id);
CREATE INDEX IF NOT EXISTS idx_hg_inc_to ON hg_incidences(space_pk, to_pk, relation_type, inc_id);
CREATE INDEX IF NOT EXISTS idx_hg_inc_space_rel ON hg_incidences(space_pk, relation_type, inc_id);
CREATE INDEX IF NOT EXISTS idx_hg_inc_space_uri ON hg_incidences(space_pk, uri_pk) WHERE uri_pk IS NOT NULL;
CREATE INDEX IF NOT EXISTS idx_hg_inc_space_orient ON hg_incidences(space_pk, orientation) WHERE orientation = 'undirected';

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

CREATE TABLE IF NOT EXISTS hg_accepted_resolutions (
    space_id TEXT NOT NULL,
    resolution_key TEXT NOT NULL,
    from_cell_id TEXT NOT NULL,
    target_cell_id TEXT NOT NULL,
    relation_type TEXT NOT NULL,
    confidence REAL NOT NULL,
    notes TEXT,
    review_status TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    PRIMARY KEY (space_id, resolution_key)
);
CREATE INDEX IF NOT EXISTS idx_hg_res_space_from
    ON hg_accepted_resolutions(space_id, from_cell_id, resolution_key);
CREATE INDEX IF NOT EXISTS idx_hg_res_space_rel
    ON hg_accepted_resolutions(space_id, relation_type, resolution_key);

CREATE TABLE IF NOT EXISTS hg_evidence (
    space_id TEXT NOT NULL,
    evidence_id TEXT NOT NULL,
    kind TEXT NOT NULL,
    subject_cell_id TEXT NOT NULL,
    target_cell_id TEXT,
    verdict TEXT NOT NULL,
    scope TEXT NOT NULL,
    confidence REAL NOT NULL,
    observation_count INTEGER,
    review_status TEXT NOT NULL,
    source_uri TEXT NOT NULL,
    recorded_at INTEGER NOT NULL,
    watermarks_json TEXT NOT NULL DEFAULT '[]',
    propagation_scopes_json TEXT NOT NULL DEFAULT '[]',
    witness_json TEXT,
    PRIMARY KEY (space_id, evidence_id)
);
CREATE INDEX IF NOT EXISTS idx_hg_ev_space_subject
    ON hg_evidence(space_id, subject_cell_id, evidence_id);
CREATE INDEX IF NOT EXISTS idx_hg_ev_space_kind
    ON hg_evidence(space_id, kind, evidence_id);

CREATE TABLE IF NOT EXISTS hg_mat_views (
    space_pk INTEGER NOT NULL,
    view_id TEXT NOT NULL,
    relation_types_json TEXT NOT NULL DEFAULT '[]',
    priority_relation_types_json TEXT NOT NULL DEFAULT '[]',
    source_context_id TEXT,
    source_cell_types_json TEXT NOT NULL DEFAULT '[]',
    exclude_target_contexts_json TEXT NOT NULL DEFAULT '[]',
    exclude_target_cell_types_json TEXT NOT NULL DEFAULT '[]',
    max_depth INTEGER NOT NULL,
    max_visited_per_source INTEGER,
    PRIMARY KEY (space_pk, view_id)
);

CREATE TABLE IF NOT EXISTS hg_mat_reach (
    space_pk INTEGER NOT NULL,
    view_id TEXT NOT NULL,
    source_pk INTEGER NOT NULL,
    target_pk INTEGER NOT NULL,
    min_hops INTEGER NOT NULL,
    has_priority INTEGER NOT NULL DEFAULT 1,
    PRIMARY KEY (space_pk, view_id, source_pk, target_pk)
);
CREATE INDEX IF NOT EXISTS idx_hg_mat_reach_target
    ON hg_mat_reach(space_pk, view_id, target_pk, source_pk);

CREATE TABLE IF NOT EXISTS hg_morphisms (
    morphism_id TEXT PRIMARY KEY,
    source_space_id TEXT NOT NULL,
    target_space_id TEXT NOT NULL,
    morphism_type TEXT NOT NULL,
    morphism_json TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_hg_morphisms_source
    ON hg_morphisms(source_space_id, morphism_id);
CREATE INDEX IF NOT EXISTS idx_hg_morphisms_target
    ON hg_morphisms(target_space_id, morphism_id);

CREATE TABLE IF NOT EXISTS hg_sessions (
    session_id TEXT PRIMARY KEY,
    active_branch TEXT NOT NULL,
    note TEXT NOT NULL DEFAULT ''
);

CREATE TABLE IF NOT EXISTS hg_session_snapshots (
    session_id TEXT NOT NULL REFERENCES hg_sessions(session_id) ON DELETE CASCADE,
    branch_name TEXT NOT NULL,
    seq INTEGER NOT NULL CHECK (seq >= 1),
    payload_json TEXT NOT NULL,
    note TEXT NOT NULL DEFAULT '',
    PRIMARY KEY (session_id, branch_name, seq)
);

CREATE TABLE IF NOT EXISTS hg_session_reviews (
    review_seq INTEGER PRIMARY KEY AUTOINCREMENT,
    session_id TEXT NOT NULL REFERENCES hg_sessions(session_id) ON DELETE CASCADE,
    branch_name TEXT NOT NULL,
    item_id TEXT NOT NULL,
    decision TEXT NOT NULL CHECK (decision IN ('accepted', 'rejected', 'rolled_back')),
    reviewer_id TEXT NOT NULL,
    reason TEXT NOT NULL,
    seq INTEGER NOT NULL CHECK (seq >= 1),
    FOREIGN KEY (session_id, branch_name, seq)
        REFERENCES hg_session_snapshots(session_id, branch_name, seq)
        ON DELETE CASCADE
);
CREATE INDEX IF NOT EXISTS idx_hg_session_reviews_branch
    ON hg_session_reviews(session_id, branch_name, seq, item_id);

CREATE TABLE IF NOT EXISTS hg_resolution_history (
    history_id INTEGER PRIMARY KEY AUTOINCREMENT,
    space_id TEXT NOT NULL REFERENCES hg_spaces(space_id),
    resolution_key TEXT NOT NULL,
    event_kind TEXT NOT NULL CHECK (event_kind IN ('upsert', 'remove', 'migrated')),
    from_cell_id TEXT NOT NULL,
    target_cell_id TEXT NOT NULL,
    relation_type TEXT NOT NULL,
    confidence REAL NOT NULL,
    notes TEXT,
    review_status TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_hg_res_hist_key
    ON hg_resolution_history(space_id, resolution_key, history_id);

CREATE TABLE IF NOT EXISTS hg_evidence_history (
    history_id INTEGER PRIMARY KEY AUTOINCREMENT,
    space_id TEXT NOT NULL REFERENCES hg_spaces(space_id),
    evidence_id TEXT NOT NULL,
    event_kind TEXT NOT NULL CHECK (event_kind IN ('upsert', 'remove', 'migrated')),
    kind TEXT NOT NULL,
    subject_cell_id TEXT NOT NULL,
    target_cell_id TEXT,
    verdict TEXT NOT NULL,
    scope TEXT NOT NULL,
    confidence REAL NOT NULL,
    observation_count INTEGER,
    review_status TEXT NOT NULL,
    source_uri TEXT NOT NULL,
    recorded_at INTEGER NOT NULL,
    watermarks_json TEXT NOT NULL DEFAULT '[]',
    propagation_scopes_json TEXT NOT NULL DEFAULT '[]',
    witness_json TEXT
);
CREATE INDEX IF NOT EXISTS idx_hg_ev_hist_key
    ON hg_evidence_history(space_id, evidence_id, history_id);
";

const WAL_RETRY_ATTEMPTS: usize = 30;

pub(crate) fn initialize_schema(conn: &mut Connection) -> Result<()> {
    retry_busy("connection_pragmas", || {
        conn.execute_batch(CONNECTION_PRAGMAS_SQL)
    })?;
    if check_schema_version(conn)? == Some(SQLITE_SCHEMA_VERSION_NUM) {
        return Ok(());
    }
    ensure_wal_mode(conn)?;
    let tx = conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|err| sql_err("initialize_schema.begin", err))?;
    if check_schema_version(&tx)? == Some(SQLITE_SCHEMA_VERSION_NUM) {
        tx.commit()
            .map_err(|err| sql_err("initialize_schema.commit", err))?;
        return Ok(());
    }
    migrate_to_v3(&tx)?;
    migrate_to_v5(&tx)?;
    migrate_to_v6(&tx)?;
    migrate_to_v7(&tx)?;
    tx.execute(
        "INSERT INTO hg_meta (key, value) VALUES ('hg_sqlite_schema_version', ?1)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![SQLITE_SCHEMA_VERSION],
    )
    .map_err(|err| sql_err("set_schema_version", err))?;
    tx.commit()
        .map_err(|err| sql_err("initialize_schema.commit", err))?;
    Ok(())
}

fn check_schema_version(conn: &Connection) -> Result<Option<u32>> {
    let Some(raw) = current_schema_version(conn)? else {
        return Ok(None);
    };
    let parsed: u32 = raw.parse().map_err(|_| {
        CoreError::storage_failure(
            "schema_version",
            format!("invalid database schema version {raw:?}"),
        )
    })?;
    if parsed > SQLITE_SCHEMA_VERSION_NUM {
        return Err(CoreError::storage_failure(
            "schema_version",
            format!(
                "database schema version {parsed} is newer than supported version {SQLITE_SCHEMA_VERSION_NUM}"
            ),
        ));
    }
    Ok(Some(parsed))
}

fn is_busy_or_locked(err: &rusqlite::Error) -> bool {
    matches!(
        err,
        rusqlite::Error::SqliteFailure(e, _)
            if matches!(e.code, ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked)
    )
}

pub(crate) fn retry_busy<T>(op: &str, mut f: impl FnMut() -> rusqlite::Result<T>) -> Result<T> {
    let mut attempt = 0usize;
    loop {
        match f() {
            Ok(val) => return Ok(val),
            Err(err) if is_busy_or_locked(&err) && attempt < WAL_RETRY_ATTEMPTS => {
                attempt += 1;
                let sleep_ms = (5 * attempt.min(10)) as u64;
                std::thread::sleep(Duration::from_millis(sleep_ms));
            }
            Err(err) => return Err(sql_err(op, err)),
        }
    }
}

fn ensure_wal_mode(conn: &Connection) -> Result<()> {
    let mut attempt = 0usize;
    loop {
        let mode_res: rusqlite::Result<String> =
            conn.query_row("PRAGMA journal_mode", [], |row| row.get(0));
        let mode = match mode_res {
            Ok(m) => m,
            Err(err) if is_busy_or_locked(&err) && attempt < WAL_RETRY_ATTEMPTS => {
                attempt += 1;
                std::thread::sleep(Duration::from_millis((5 * attempt.min(10)) as u64));
                continue;
            }
            Err(err) => return Err(sql_err("query_journal_mode", err)),
        };
        let lower = mode.to_ascii_lowercase();
        if lower == "wal" || lower == "memory" {
            return Ok(());
        }
        match conn.query_row("PRAGMA journal_mode = WAL", [], |row| {
            row.get::<_, String>(0)
        }) {
            Ok(_) => return Ok(()),
            Err(err) if is_busy_or_locked(&err) && attempt < WAL_RETRY_ATTEMPTS => {
                attempt += 1;
                std::thread::sleep(Duration::from_millis((5 * attempt.min(10)) as u64));
            }
            Err(err) => return Err(sql_err("set_journal_mode_wal", err)),
        }
    }
}

fn current_schema_version(conn: &Connection) -> Result<Option<String>> {
    let has_meta: Option<i64> = retry_busy("check_hg_meta", || {
        conn.query_row(
            "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'hg_meta'",
            [],
            |row| row.get(0),
        )
        .optional()
    })?;
    if has_meta.is_none() {
        return Ok(None);
    }
    retry_busy("query_schema_version", || {
        conn.query_row(
            "SELECT value FROM hg_meta WHERE key = 'hg_sqlite_schema_version'",
            [],
            |row| row.get(0),
        )
        .optional()
    })
}

pub(crate) fn table_has_column(conn: &Connection, table: &str, column: &str) -> Result<bool> {
    let sql = format!("PRAGMA table_info({table})");
    let mut stmt = conn
        .prepare(&sql)
        .map_err(|err| sql_err("table_has_column.prepare", err))?;
    let rows = stmt
        .query_map([], |row| row.get::<_, String>(1))
        .map_err(|err| sql_err("table_has_column.query", err))?;
    for name in rows {
        if name.map_err(|err| sql_err("table_has_column.row", err))? == column {
            return Ok(true);
        }
    }
    Ok(false)
}
