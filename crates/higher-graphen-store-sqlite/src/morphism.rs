//! Persistent [`Morphism`] storage in `hg_morphisms`.

use crate::codec::{from_json, normalize_required, sql_err, to_json};
use crate::patch::SqliteSpaceTx;
use crate::read::require_space_exists;
use higher_graphen_core::{Id, Result};
use higher_graphen_structure::morphism::{Morphism, MorphismType};
use rusqlite::{params, types::Value, Connection, OptionalExtension};

fn morphism_type_key(mt: &MorphismType) -> String {
    match mt {
        MorphismType::Abstraction => "abstraction".to_owned(),
        MorphismType::Refinement => "refinement".to_owned(),
        MorphismType::Translation => "translation".to_owned(),
        MorphismType::Projection => "projection".to_owned(),
        MorphismType::Lift => "lift".to_owned(),
        MorphismType::Migration => "migration".to_owned(),
        MorphismType::Interpretation => "interpretation".to_owned(),
        MorphismType::Custom(custom) => format!("custom:{custom}"),
    }
}

pub(crate) fn upsert_morphism(conn: &Connection, morphism: &Morphism) -> Result<()> {
    require_space_exists(conn, &morphism.source_space_id)?;
    require_space_exists(conn, &morphism.target_space_id)?;
    normalize_required("morphism.name", morphism.name.clone())?;
    let json = to_json("upsert_morphism.encode", morphism)?;
    let kind = morphism_type_key(&morphism.morphism_type);
    conn.prepare_cached(
        "INSERT INTO hg_morphisms (morphism_id, source_space_id, target_space_id, morphism_type, morphism_json)
         VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT(morphism_id) DO UPDATE SET
            source_space_id = excluded.source_space_id,
            target_space_id = excluded.target_space_id,
            morphism_type = excluded.morphism_type,
            morphism_json = excluded.morphism_json",
    )
    .map_err(|err| sql_err("upsert_morphism.prepare", err))?
    .execute(params![
        morphism.id.as_str(),
        morphism.source_space_id.as_str(),
        morphism.target_space_id.as_str(),
        kind,
        json,
    ])
    .map_err(|err| sql_err("upsert_morphism.exec", err))?;
    Ok(())
}

pub(crate) fn remove_morphism(conn: &Connection, morphism_id: &Id) -> Result<bool> {
    let deleted = conn
        .prepare_cached("DELETE FROM hg_morphisms WHERE morphism_id = ?1")
        .map_err(|err| sql_err("remove_morphism.prepare", err))?
        .execute(params![morphism_id.as_str()])
        .map_err(|err| sql_err("remove_morphism.exec", err))?;
    Ok(deleted > 0)
}

pub(crate) fn get_morphism(conn: &Connection, morphism_id: &Id) -> Result<Option<Morphism>> {
    let raw: Option<String> = conn
        .prepare_cached("SELECT morphism_json FROM hg_morphisms WHERE morphism_id = ?1")
        .map_err(|err| sql_err("get_morphism.prepare", err))?
        .query_row(params![morphism_id.as_str()], |r| r.get(0))
        .optional()
        .map_err(|err| sql_err("get_morphism.query", err))?;
    match raw {
        Some(json) => Ok(Some(from_json("get_morphism.decode", &json)?)),
        None => Ok(None),
    }
}

pub(crate) fn list_morphisms(
    conn: &Connection,
    source_space_id: Option<&Id>,
    target_space_id: Option<&Id>,
) -> Result<Vec<Morphism>> {
    let mut clauses = Vec::new();
    let mut args = Vec::new();
    if let Some(src) = source_space_id {
        let idx = args.len() + 1;
        clauses.push(format!("source_space_id = ?{idx}"));
        args.push(Value::Text(src.as_str().to_owned()));
    }
    if let Some(tgt) = target_space_id {
        let idx = args.len() + 1;
        clauses.push(format!("target_space_id = ?{idx}"));
        args.push(Value::Text(tgt.as_str().to_owned()));
    }
    let where_sql = if clauses.is_empty() {
        String::new()
    } else {
        format!(" WHERE {}", clauses.join(" AND "))
    };
    let sql = format!("SELECT morphism_json FROM hg_morphisms{where_sql} ORDER BY morphism_id");
    let mut stmt = conn
        .prepare_cached(&sql)
        .map_err(|err| sql_err("list_morphisms.prepare", err))?;
    let mut rows = stmt
        .query(rusqlite::params_from_iter(args))
        .map_err(|err| sql_err("list_morphisms.query", err))?;
    let mut out = Vec::new();
    while let Some(row) = rows
        .next()
        .map_err(|err| sql_err("list_morphisms.next", err))?
    {
        let json: String = row
            .get(0)
            .map_err(|err| sql_err("list_morphisms.get", err))?;
        out.push(from_json("list_morphisms.decode", &json)?);
    }
    Ok(out)
}

impl<'a> SqliteSpaceTx<'a> {
    /// Inserts or updates a persistent [`Morphism`] in `hg_morphisms` inside this transaction.
    pub fn upsert_morphism(&mut self, morphism: &Morphism) -> Result<()> {
        upsert_morphism(self.connection(), morphism)
    }

    /// Removes a persistent [`Morphism`] from `hg_morphisms` inside this transaction.
    pub fn remove_morphism(&mut self, morphism_id: &Id) -> Result<bool> {
        remove_morphism(self.connection(), morphism_id)
    }
}
