//! Surrogate integer primary-key lookups and URI interning for Schema v3.

use crate::codec::{malformed, sql_err};
use higher_graphen_core::{Id, Result};
use rusqlite::{params, Connection, OptionalExtension};

pub(crate) fn space_pk_opt(conn: &Connection, space_id: &Id) -> Result<Option<i64>> {
    conn.prepare_cached("SELECT space_pk FROM hg_spaces WHERE space_id = ?1")
        .map_err(|err| sql_err("space_pk.prepare", err))?
        .query_row(params![space_id.as_str()], |row| row.get(0))
        .optional()
        .map_err(|err| sql_err("space_pk.query", err))
}

pub(crate) fn require_space_pk(conn: &Connection, space_id: &Id) -> Result<i64> {
    space_pk_opt(conn, space_id)?.ok_or_else(|| {
        malformed(
            "space_id",
            format!("identifier {space_id} does not exist in the store"),
        )
    })
}

pub(crate) fn cell_pk_opt(conn: &Connection, cell_id: &Id) -> Result<Option<i64>> {
    conn.prepare_cached("SELECT cell_pk FROM hg_cells WHERE cell_id = ?1")
        .map_err(|err| sql_err("cell_pk.prepare", err))?
        .query_row(params![cell_id.as_str()], |row| row.get(0))
        .optional()
        .map_err(|err| sql_err("cell_pk.query", err))
}

pub(crate) fn require_cell_pk(conn: &Connection, field: &str, cell_id: &Id) -> Result<i64> {
    cell_pk_opt(conn, cell_id)?.ok_or_else(|| {
        malformed(
            field,
            format!("identifier {cell_id} does not exist in the store"),
        )
    })
}

pub(crate) fn cell_pk_and_space_id(
    conn: &Connection,
    field: &str,
    cell_id: &Id,
) -> Result<(i64, Id)> {
    let row: Option<(i64, String)> = conn
        .prepare_cached(
            "SELECT c.cell_pk, s.space_id
             FROM hg_cells c
             JOIN hg_spaces s ON s.space_pk = c.space_pk
             WHERE c.cell_id = ?1",
        )
        .map_err(|err| sql_err("cell_pk_space.prepare", err))?
        .query_row(params![cell_id.as_str()], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .optional()
        .map_err(|err| sql_err("cell_pk_space.query", err))?;
    let Some((pk, space_str)) = row else {
        return Err(malformed(
            field,
            format!("identifier {cell_id} does not exist in the store"),
        ));
    };
    Ok((pk, Id::new(space_str)?))
}

pub(crate) fn lookup_uri_pk_opt(conn: &Connection, uri: &str) -> Result<Option<i64>> {
    conn.prepare_cached("SELECT uri_pk FROM hg_uris WHERE uri = ?1")
        .map_err(|err| sql_err("lookup_uri_pk.prepare", err))?
        .query_row(params![uri], |row| row.get(0))
        .optional()
        .map_err(|err| sql_err("lookup_uri_pk.query", err))
}

pub(crate) fn intern_uri_opt(conn: &Connection, uri: Option<&str>) -> Result<Option<i64>> {
    let Some(u) = uri else {
        return Ok(None);
    };
    if let Some(pk) = lookup_uri_pk_opt(conn, u)? {
        return Ok(Some(pk));
    }
    conn.prepare_cached("INSERT OR IGNORE INTO hg_uris (uri) VALUES (?1)")
        .map_err(|err| sql_err("intern_uri.insert.prepare", err))?
        .execute(params![u])
        .map_err(|err| sql_err("intern_uri.insert.exec", err))?;
    lookup_uri_pk_opt(conn, u)
}
