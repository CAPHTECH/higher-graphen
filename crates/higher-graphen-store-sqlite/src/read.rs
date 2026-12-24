//! Indexed SQLite read queries implementing HigherGraphen's [`SpaceReader`].

use crate::codec::{from_json, malformed, row_to_cell, row_to_complex, row_to_incidence, sql_err};
use higher_graphen_core::{Id, Result};
use higher_graphen_structure::space::{
    Cell, CellQuery, Complex, Incidence, IncidenceQuery, Space, SpaceSnapshot, TraversalDirection,
};
use rusqlite::{params, types::Value, Connection, OptionalExtension};
use std::collections::BTreeSet;

pub(crate) const CELL_SELECT: &str =
    "SELECT cell_id, space_id, dimension, cell_type, label, source_kind, source_uri, source_local_id, confidence, provenance_json, boundary_json, coboundary_json, contexts_json FROM hg_cells";

pub(crate) const INC_SELECT: &str =
    "SELECT inc_id, space_id, from_cell_id, to_cell_id, relation_type, orientation, weight, source_kind, source_uri, source_local_id, confidence, provenance_json FROM hg_incidences";

pub(crate) const CX_SELECT: &str =
    "SELECT complex_id, space_id, name, complex_type_json, max_dimension, cell_ids_json, incidence_ids_json FROM hg_complexes";

pub(crate) fn get_meta(conn: &Connection, key: &str) -> Result<Option<String>> {
    conn.query_row(
        "SELECT value FROM hg_meta WHERE key = ?1",
        params![key],
        |row| row.get(0),
    )
    .optional()
    .map_err(|err| sql_err("get_meta", err))
}

pub(crate) struct SpaceRow {
    pub(crate) name: String,
    pub(crate) description: Option<String>,
    pub(crate) space_only_contexts: Vec<Id>,
}

pub(crate) fn get_space_row(conn: &Connection, space_id: &Id) -> Result<Option<SpaceRow>> {
    let row = conn
        .query_row(
            "SELECT name, description, space_only_contexts_json FROM hg_spaces WHERE space_id = ?1",
            params![space_id.as_str()],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, Option<String>>(1)?,
                    r.get::<_, String>(2)?,
                ))
            },
        )
        .optional()
        .map_err(|err| sql_err("get_space_row", err))?;
    let Some((name, description, raw_contexts)) = row else {
        return Ok(None);
    };
    let space_only_contexts: Vec<Id> = from_json("decode_space_contexts", &raw_contexts)?;
    Ok(Some(SpaceRow {
        name,
        description,
        space_only_contexts,
    }))
}

pub(crate) fn get_space(conn: &Connection, id: &Id) -> Result<Option<Space>> {
    let Some(row) = get_space_row(conn, id)? else {
        return Ok(None);
    };
    let cell_ids = load_ids(
        conn,
        "SELECT cell_id FROM hg_cells WHERE space_id = ?1 ORDER BY cell_id",
        id,
    )?;
    let incidence_ids = load_ids(
        conn,
        "SELECT inc_id FROM hg_incidences WHERE space_id = ?1 ORDER BY inc_id",
        id,
    )?;
    let complex_ids = load_ids(
        conn,
        "SELECT complex_id FROM hg_complexes WHERE space_id = ?1 ORDER BY complex_id",
        id,
    )?;
    let mut contexts: BTreeSet<Id> = row.space_only_contexts.into_iter().collect();
    contexts.extend(load_ids(
        conn,
        "SELECT DISTINCT context_id FROM hg_cell_contexts WHERE space_id = ?1 ORDER BY context_id",
        id,
    )?);
    Ok(Some(Space {
        id: id.clone(),
        name: row.name,
        description: row.description,
        cell_ids,
        incidence_ids,
        complex_ids,
        context_ids: contexts.into_iter().collect(),
    }))
}

pub(crate) fn list_spaces(conn: &Connection) -> Result<Vec<Space>> {
    let mut stmt = conn
        .prepare_cached("SELECT space_id FROM hg_spaces ORDER BY space_id")
        .map_err(|err| sql_err("list_spaces.prepare", err))?;
    let raw_ids = stmt
        .query_map([], |row| row.get::<_, String>(0))
        .map_err(|err| sql_err("list_spaces.query", err))?;
    let mut spaces = Vec::new();
    for item in raw_ids {
        let id = Id::new(item.map_err(|err| sql_err("list_spaces.row", err))?)?;
        if let Some(space) = get_space(conn, &id)? {
            spaces.push(space);
        }
    }
    Ok(spaces)
}

pub(crate) fn get_cell(conn: &Connection, id: &Id) -> Result<Option<Cell>> {
    let sql = format!("{CELL_SELECT} WHERE cell_id = ?1");
    let mut stmt = conn
        .prepare_cached(&sql)
        .map_err(|err| sql_err("get_cell.prepare", err))?;
    let mut rows = stmt
        .query(params![id.as_str()])
        .map_err(|err| sql_err("get_cell.query", err))?;
    match rows.next().map_err(|err| sql_err("get_cell.next", err))? {
        Some(row) => Ok(Some(row_to_cell(row)?)),
        None => Ok(None),
    }
}

pub(crate) fn get_incidence(conn: &Connection, id: &Id) -> Result<Option<Incidence>> {
    let sql = format!("{INC_SELECT} WHERE inc_id = ?1");
    let mut stmt = conn
        .prepare_cached(&sql)
        .map_err(|err| sql_err("get_incidence.prepare", err))?;
    let mut rows = stmt
        .query(params![id.as_str()])
        .map_err(|err| sql_err("get_incidence.query", err))?;
    match rows
        .next()
        .map_err(|err| sql_err("get_incidence.next", err))?
    {
        Some(row) => Ok(Some(row_to_incidence(row)?)),
        None => Ok(None),
    }
}

pub(crate) fn get_complex(conn: &Connection, id: &Id) -> Result<Option<Complex>> {
    let sql = format!("{CX_SELECT} WHERE complex_id = ?1");
    let mut stmt = conn
        .prepare_cached(&sql)
        .map_err(|err| sql_err("get_complex.prepare", err))?;
    let mut rows = stmt
        .query(params![id.as_str()])
        .map_err(|err| sql_err("get_complex.query", err))?;
    match rows
        .next()
        .map_err(|err| sql_err("get_complex.next", err))?
    {
        Some(row) => Ok(Some(row_to_complex(row)?)),
        None => Ok(None),
    }
}

pub(crate) fn query_cells(conn: &Connection, query: &CellQuery) -> Result<Vec<Cell>> {
    let mut clauses = Vec::new();
    let mut args = Vec::new();
    push_eq_str(&mut clauses, &mut args, "space_id", query.space_id.as_ref());
    push_eq_text(
        &mut clauses,
        &mut args,
        "cell_type",
        query.cell_type.as_deref(),
    );
    if let Some(dim) = query.dimension {
        push_clause(
            &mut clauses,
            &mut args,
            "dimension",
            Value::Integer(i64::from(dim)),
        );
    }
    push_eq_text(
        &mut clauses,
        &mut args,
        "source_uri",
        query.source_uri.as_deref(),
    );
    if let Some(ctx) = &query.context_id {
        let idx = args.len() + 1;
        clauses.push(format!(
            "EXISTS (SELECT 1 FROM hg_cell_contexts cc WHERE cc.cell_id = hg_cells.cell_id AND cc.context_id = ?{idx})"
        ));
        args.push(Value::Text(ctx.as_str().to_owned()));
    }
    let sql = build_where_sql(CELL_SELECT, &clauses, "cell_id");
    collect_cells(conn, &sql, args)
}

pub(crate) fn query_incidences(
    conn: &Connection,
    query: &IncidenceQuery,
) -> Result<Vec<Incidence>> {
    let mut clauses = Vec::new();
    let mut args = Vec::new();
    push_eq_str(&mut clauses, &mut args, "space_id", query.space_id.as_ref());
    push_eq_str(
        &mut clauses,
        &mut args,
        "from_cell_id",
        query.from_cell_id.as_ref(),
    );
    push_eq_str(
        &mut clauses,
        &mut args,
        "to_cell_id",
        query.to_cell_id.as_ref(),
    );
    push_eq_text(
        &mut clauses,
        &mut args,
        "relation_type",
        query.relation_type.as_deref(),
    );
    push_eq_text(
        &mut clauses,
        &mut args,
        "source_uri",
        query.source_uri.as_deref(),
    );
    let sql = build_where_sql(INC_SELECT, &clauses, "inc_id");
    collect_incidences(conn, &sql, args)
}

pub(crate) fn list_cells_in_space(conn: &Connection, space_id: &Id) -> Result<Vec<Cell>> {
    require_space_exists(conn, space_id)?;
    let sql = format!("{CELL_SELECT} WHERE space_id = ?1 ORDER BY cell_id");
    collect_cells(conn, &sql, vec![Value::Text(space_id.as_str().to_owned())])
}

pub(crate) fn list_incidences_in_space(conn: &Connection, space_id: &Id) -> Result<Vec<Incidence>> {
    require_space_exists(conn, space_id)?;
    let sql = format!("{INC_SELECT} WHERE space_id = ?1 ORDER BY inc_id");
    collect_incidences(conn, &sql, vec![Value::Text(space_id.as_str().to_owned())])
}

pub(crate) fn list_complexes_in_space(conn: &Connection, space_id: &Id) -> Result<Vec<Complex>> {
    require_space_exists(conn, space_id)?;
    let sql = format!("{CX_SELECT} WHERE space_id = ?1 ORDER BY complex_id");
    collect_complexes(conn, &sql, vec![Value::Text(space_id.as_str().to_owned())])
}

pub(crate) fn space_has_undirected(conn: &Connection, space_id: &Id) -> Result<bool> {
    let flag: Option<i64> = conn
        .prepare_cached("SELECT has_undirected FROM hg_spaces WHERE space_id = ?1")
        .map_err(|err| sql_err("space_has_undirected.prepare", err))?
        .query_row(params![space_id.as_str()], |row| row.get(0))
        .optional()
        .map_err(|err| sql_err("space_has_undirected.query", err))?;
    Ok(flag.unwrap_or(0) != 0)
}

pub(crate) fn incident_edges(
    conn: &Connection,
    space_id: &Id,
    cell_id: &Id,
    direction: TraversalDirection,
    relation_types: &[String],
) -> Result<Vec<Incidence>> {
    let has_undirected = space_has_undirected(conn, space_id)?;
    let mut args = vec![
        Value::Text(space_id.as_str().to_owned()),
        Value::Text(cell_id.as_str().to_owned()),
    ];
    let rel_clause = build_rel_clause(relation_types, &mut args);
    let sql = match (direction, has_undirected) {
        (TraversalDirection::Outgoing, false) => format!(
            "{INC_SELECT} WHERE space_id = ?1 AND from_cell_id = ?2{rel_clause}
             ORDER BY inc_id"
        ),
        (TraversalDirection::Incoming, false) => format!(
            "{INC_SELECT} WHERE space_id = ?1 AND to_cell_id = ?2{rel_clause}
             ORDER BY inc_id"
        ),
        (TraversalDirection::Outgoing, true) => format!(
            "{INC_SELECT} WHERE space_id = ?1 AND from_cell_id = ?2{rel_clause}
             UNION
             {INC_SELECT} WHERE space_id = ?1 AND to_cell_id = ?2 AND orientation = 'undirected'{rel_clause}
             ORDER BY inc_id"
        ),
        (TraversalDirection::Incoming, true) => format!(
            "{INC_SELECT} WHERE space_id = ?1 AND to_cell_id = ?2{rel_clause}
             UNION
             {INC_SELECT} WHERE space_id = ?1 AND from_cell_id = ?2 AND orientation = 'undirected'{rel_clause}
             ORDER BY inc_id"
        ),
        (TraversalDirection::Both, _) => format!(
            "{INC_SELECT} WHERE space_id = ?1 AND from_cell_id = ?2{rel_clause}
             UNION
             {INC_SELECT} WHERE space_id = ?1 AND to_cell_id = ?2{rel_clause}
             ORDER BY inc_id"
        ),
    };
    collect_incidences(conn, &sql, args)
}

pub(crate) fn count_cells_in_space(conn: &Connection, space_id: &Id) -> Result<usize> {
    let count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM hg_cells WHERE space_id = ?1",
            params![space_id.as_str()],
            |row| row.get(0),
        )
        .map_err(|err| sql_err("count_cells_in_space", err))?;
    Ok(count.max(0) as usize)
}

pub(crate) fn export_snapshot(conn: &Connection) -> Result<SpaceSnapshot> {
    let spaces = list_spaces(conn)?;
    let cells = collect_cells(conn, &format!("{CELL_SELECT} ORDER BY cell_id"), Vec::new())?;
    let incidences =
        collect_incidences(conn, &format!("{INC_SELECT} ORDER BY inc_id"), Vec::new())?;
    let complexes = collect_complexes(
        conn,
        &format!("{CX_SELECT} ORDER BY complex_id"),
        Vec::new(),
    )?;
    Ok(SpaceSnapshot {
        spaces,
        cells,
        incidences,
        complexes,
    })
}

pub(crate) fn require_space_exists(conn: &Connection, space_id: &Id) -> Result<()> {
    let exists: Option<i64> = conn
        .query_row(
            "SELECT 1 FROM hg_spaces WHERE space_id = ?1",
            params![space_id.as_str()],
            |row| row.get(0),
        )
        .optional()
        .map_err(|err| sql_err("require_space_exists", err))?;
    if exists.is_some() {
        Ok(())
    } else {
        Err(malformed(
            "space_id",
            format!("identifier {space_id} does not exist in the store"),
        ))
    }
}

pub(crate) fn load_ids(conn: &Connection, sql: &str, arg: &Id) -> Result<Vec<Id>> {
    let mut stmt = conn
        .prepare_cached(sql)
        .map_err(|err| sql_err("load_ids.prepare", err))?;
    let rows = stmt
        .query_map(params![arg.as_str()], |row| row.get::<_, String>(0))
        .map_err(|err| sql_err("load_ids.query", err))?;
    let mut out = Vec::new();
    for item in rows {
        out.push(Id::new(item.map_err(|err| sql_err("load_ids.row", err))?)?);
    }
    Ok(out)
}

fn push_eq_str(clauses: &mut Vec<String>, args: &mut Vec<Value>, col: &str, val: Option<&Id>) {
    if let Some(id) = val {
        push_clause(clauses, args, col, Value::Text(id.as_str().to_owned()));
    }
}

fn push_eq_text(clauses: &mut Vec<String>, args: &mut Vec<Value>, col: &str, val: Option<&str>) {
    if let Some(text) = val {
        push_clause(clauses, args, col, Value::Text(text.to_owned()));
    }
}

fn push_clause(clauses: &mut Vec<String>, args: &mut Vec<Value>, col: &str, val: Value) {
    let idx = args.len() + 1;
    clauses.push(format!("{col} = ?{idx}"));
    args.push(val);
}

fn build_where_sql(base: &str, clauses: &[String], order_by: &str) -> String {
    if clauses.is_empty() {
        format!("{base} ORDER BY {order_by}")
    } else {
        format!("{base} WHERE {} ORDER BY {order_by}", clauses.join(" AND "))
    }
}

pub(crate) fn build_rel_clause(relation_types: &[String], args: &mut Vec<Value>) -> String {
    if relation_types.is_empty() {
        return String::new();
    }
    let start = args.len() + 1;
    let placeholders: Vec<String> = relation_types
        .iter()
        .enumerate()
        .map(|(offset, rel)| {
            args.push(Value::Text(rel.clone()));
            format!("?{}", start + offset)
        })
        .collect();
    format!(" AND relation_type IN ({})", placeholders.join(", "))
}

fn collect_cells(conn: &Connection, sql: &str, args: Vec<Value>) -> Result<Vec<Cell>> {
    let mut stmt = conn
        .prepare_cached(sql)
        .map_err(|err| sql_err("collect_cells.prepare", err))?;
    let mut rows = stmt
        .query(rusqlite::params_from_iter(args))
        .map_err(|err| sql_err("collect_cells.query", err))?;
    let mut out = Vec::new();
    while let Some(row) = rows
        .next()
        .map_err(|err| sql_err("collect_cells.next", err))?
    {
        out.push(row_to_cell(row)?);
    }
    Ok(out)
}

pub(crate) fn collect_incidences(
    conn: &Connection,
    sql: &str,
    args: Vec<Value>,
) -> Result<Vec<Incidence>> {
    let mut stmt = conn
        .prepare_cached(sql)
        .map_err(|err| sql_err("collect_incidences.prepare", err))?;
    let mut rows = stmt
        .query(rusqlite::params_from_iter(args))
        .map_err(|err| sql_err("collect_incidences.query", err))?;
    let mut out = Vec::new();
    while let Some(row) = rows
        .next()
        .map_err(|err| sql_err("collect_incidences.next", err))?
    {
        out.push(row_to_incidence(row)?);
    }
    Ok(out)
}

fn collect_complexes(conn: &Connection, sql: &str, args: Vec<Value>) -> Result<Vec<Complex>> {
    let mut stmt = conn
        .prepare_cached(sql)
        .map_err(|err| sql_err("collect_complexes.prepare", err))?;
    let mut rows = stmt
        .query(rusqlite::params_from_iter(args))
        .map_err(|err| sql_err("collect_complexes.query", err))?;
    let mut out = Vec::new();
    while let Some(row) = rows
        .next()
        .map_err(|err| sql_err("collect_complexes.next", err))?
    {
        out.push(row_to_complex(row)?);
    }
    Ok(out)
}
