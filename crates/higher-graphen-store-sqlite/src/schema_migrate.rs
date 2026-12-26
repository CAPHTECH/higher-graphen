//! Transactional migration from Schema v1/v2 text-keyed tables to Schema v3 integer surrogates.

use crate::codec::sql_err;
use crate::schema::{table_has_column, DDL_SQL};
use higher_graphen_core::Result;
use rusqlite::{Connection, OptionalExtension};

pub(crate) fn table_exists(conn: &Connection, table: &str) -> Result<bool> {
    let found: Option<i64> = conn
        .query_row(
            "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1",
            [table],
            |row| row.get(0),
        )
        .optional()
        .map_err(|err| sql_err("table_exists", err))?;
    Ok(found.is_some())
}

pub(crate) fn migrate_to_v3(conn: &Connection) -> Result<()> {
    let has_cells = table_exists(conn, "hg_cells")?;
    if !has_cells || table_has_column(conn, "hg_cells", "cell_pk")? {
        conn.execute_batch(DDL_SQL)
            .map_err(|err| sql_err("initialize_schema", err))?;
        return Ok(());
    }

    let cell_has_source_kind = table_has_column(conn, "hg_cells", "source_kind")?;
    let inc_has_source_kind = table_has_column(conn, "hg_incidences", "source_kind")?;
    let space_has_undir = table_has_column(conn, "hg_spaces", "has_undirected")?;

    rename_legacy_v2_tables(conn)?;
    conn.execute_batch(DDL_SQL)
        .map_err(|err| sql_err("migrate_v3.ddl", err))?;
    copy_v2_spaces_and_uris(conn, space_has_undir)?;
    copy_v2_cells_and_incidences(conn, cell_has_source_kind, inc_has_source_kind)?;
    drop_legacy_v2_tables(conn)
}

fn rename_legacy_v2_tables(conn: &Connection) -> Result<()> {
    // Drop legacy indexes that would collide with v3 index names after renaming.
    conn.execute_batch(
        "DROP INDEX IF EXISTS idx_hg_cells_space;
         DROP INDEX IF EXISTS idx_hg_cells_space_type;
         DROP INDEX IF EXISTS idx_hg_cells_space_dim;
         DROP INDEX IF EXISTS idx_hg_cells_space_uri;
         DROP INDEX IF EXISTS idx_hg_cells_space_label;
         DROP INDEX IF EXISTS idx_hg_cell_ctx_space;
         DROP INDEX IF EXISTS idx_hg_cell_bnd_target;
         DROP INDEX IF EXISTS idx_hg_inc_from;
         DROP INDEX IF EXISTS idx_hg_inc_to;
         DROP INDEX IF EXISTS idx_hg_inc_space_rel;
         DROP INDEX IF EXISTS idx_hg_inc_space_uri;
         DROP INDEX IF EXISTS idx_hg_inc_space_orient;
         ALTER TABLE hg_spaces RENAME TO _v2_hg_spaces;
         ALTER TABLE hg_cells RENAME TO _v2_hg_cells;
         ALTER TABLE hg_cell_contexts RENAME TO _v2_hg_cell_contexts;
         ALTER TABLE hg_cell_boundaries RENAME TO _v2_hg_cell_boundaries;
         ALTER TABLE hg_incidences RENAME TO _v2_hg_incidences;",
    )
    .map_err(|err| sql_err("migrate_v3.rename", err))
}

fn copy_v2_spaces_and_uris(conn: &Connection, space_has_undir: bool) -> Result<()> {
    let space_sql = if space_has_undir {
        "INSERT INTO hg_spaces (space_id, name, description, space_only_contexts_json, has_undirected)
         SELECT space_id, name, description, space_only_contexts_json, has_undirected
         FROM _v2_hg_spaces ORDER BY space_id"
    } else {
        "INSERT INTO hg_spaces (space_id, name, description, space_only_contexts_json, has_undirected)
         SELECT s.space_id, s.name, s.description, s.space_only_contexts_json,
                CASE WHEN EXISTS (
                    SELECT 1 FROM _v2_hg_incidences i
                    WHERE i.space_id = s.space_id AND i.orientation = 'undirected'
                ) THEN 1 ELSE 0 END
         FROM _v2_hg_spaces s ORDER BY s.space_id"
    };
    conn.execute(space_sql, [])
        .map_err(|err| sql_err("migrate_v3.spaces", err))?;

    conn.execute_batch(
        "INSERT OR IGNORE INTO hg_uris (uri)
         SELECT DISTINCT source_uri FROM _v2_hg_cells WHERE source_uri IS NOT NULL;
         INSERT OR IGNORE INTO hg_uris (uri)
         SELECT DISTINCT source_uri FROM _v2_hg_incidences WHERE source_uri IS NOT NULL;",
    )
    .map_err(|err| sql_err("migrate_v3.uris", err))
}

fn copy_v2_cells_and_incidences(
    conn: &Connection,
    cell_has_source_kind: bool,
    inc_has_source_kind: bool,
) -> Result<()> {
    let cell_kind_expr = if cell_has_source_kind {
        "c.source_kind"
    } else {
        "NULL"
    };
    let cell_sql = format!(
        "INSERT INTO hg_cells (
            cell_id, space_pk, dimension, cell_type, label,
            source_kind, uri_pk, source_local_id, confidence,
            provenance_json, boundary_json, coboundary_json, contexts_json
         )
         SELECT c.cell_id, s.space_pk, c.dimension, c.cell_type, c.label,
                {cell_kind_expr}, u.uri_pk, c.source_local_id, c.confidence,
                c.provenance_json, c.boundary_json, c.coboundary_json, c.contexts_json
         FROM _v2_hg_cells c
         JOIN hg_spaces s ON s.space_id = c.space_id
         LEFT JOIN hg_uris u ON u.uri = c.source_uri
         ORDER BY c.cell_id"
    );
    conn.execute(&cell_sql, [])
        .map_err(|err| sql_err("migrate_v3.cells", err))?;

    conn.execute_batch(
        "INSERT INTO hg_cell_contexts (space_pk, cell_pk, context_id)
         SELECT s.space_pk, c.cell_pk, cc.context_id
         FROM _v2_hg_cell_contexts cc
         JOIN hg_spaces s ON s.space_id = cc.space_id
         JOIN hg_cells c ON c.cell_id = cc.cell_id;

         INSERT INTO hg_cell_boundaries (space_pk, cell_pk, boundary_cell_id)
         SELECT s.space_pk, c.cell_pk, cb.boundary_cell_id
         FROM _v2_hg_cell_boundaries cb
         JOIN hg_spaces s ON s.space_id = cb.space_id
         JOIN hg_cells c ON c.cell_id = cb.cell_id;",
    )
    .map_err(|err| sql_err("migrate_v3.cell_aux", err))?;

    let inc_kind_expr = if inc_has_source_kind {
        "i.source_kind"
    } else {
        "NULL"
    };
    let inc_sql = format!(
        "INSERT INTO hg_incidences (
            inc_id, space_pk, from_pk, to_pk, relation_type, orientation, weight,
            source_kind, uri_pk, source_local_id, confidence, provenance_json
         )
         SELECT i.inc_id, s.space_pk, cf.cell_pk, ct.cell_pk, i.relation_type, i.orientation, i.weight,
                {inc_kind_expr}, u.uri_pk, i.source_local_id, i.confidence, i.provenance_json
         FROM _v2_hg_incidences i
         JOIN hg_spaces s ON s.space_id = i.space_id
         JOIN hg_cells cf ON cf.cell_id = i.from_cell_id
         JOIN hg_cells ct ON ct.cell_id = i.to_cell_id
         LEFT JOIN hg_uris u ON u.uri = i.source_uri
         ORDER BY i.inc_id"
    );
    conn.execute(&inc_sql, [])
        .map_err(|err| sql_err("migrate_v3.incidences", err))?;
    Ok(())
}

fn drop_legacy_v2_tables(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "DROP TABLE _v2_hg_incidences;
         DROP TABLE _v2_hg_cell_boundaries;
         DROP TABLE _v2_hg_cell_contexts;
         DROP TABLE _v2_hg_cells;
         DROP TABLE _v2_hg_spaces;",
    )
    .map_err(|err| sql_err("migrate_v3.drop_legacy", err))
}

/// Additive Schema v4 -> v5 migration adding priority/bounded `hg_mat_views`
/// columns, `hg_mat_reach.has_priority`, and the `hg_morphisms` table.
pub(crate) fn migrate_to_v5(conn: &Connection) -> Result<()> {
    const ALTERS: &[(&str, &str, &str)] = &[
        (
            "hg_mat_views",
            "priority_relation_types_json",
            "TEXT NOT NULL DEFAULT '[]'",
        ),
        (
            "hg_mat_views",
            "source_cell_types_json",
            "TEXT NOT NULL DEFAULT '[]'",
        ),
        ("hg_mat_views", "max_visited_per_source", "INTEGER"),
        ("hg_mat_reach", "has_priority", "INTEGER NOT NULL DEFAULT 1"),
    ];
    for &(table, col, ddl) in ALTERS {
        if table_exists(conn, table)? && !table_has_column(conn, table, col)? {
            let sql = format!("ALTER TABLE {table} ADD COLUMN {col} {ddl}");
            conn.execute(&sql, [])
                .map_err(|err| sql_err("migrate_v5.alter", err))?;
        }
    }
    conn.execute_batch(DDL_SQL)
        .map_err(|err| sql_err("migrate_v5.ddl", err))
}

/// Additive Schema v5 -> v6 migration adding `hg_mat_views.exclude_target_cell_types_json`.
pub(crate) fn migrate_to_v6(conn: &Connection) -> Result<()> {
    if table_exists(conn, "hg_mat_views")?
        && !table_has_column(conn, "hg_mat_views", "exclude_target_cell_types_json")?
    {
        conn.execute(
            "ALTER TABLE hg_mat_views ADD COLUMN exclude_target_cell_types_json TEXT NOT NULL DEFAULT '[]'",
            [],
        )
        .map_err(|err| sql_err("migrate_v6.alter", err))?;
    }
    conn.execute_batch(DDL_SQL)
        .map_err(|err| sql_err("migrate_v6.ddl", err))
}
