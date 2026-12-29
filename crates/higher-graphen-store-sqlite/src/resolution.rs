//! Domain-neutral persistent accepted-resolution / review ledger stored in `hg_accepted_resolutions`.

use crate::codec::{normalize_required, sql_err};
use crate::read::require_space_exists;
use higher_graphen_core::{Confidence, Id, Result, ReviewStatus};
use rusqlite::{params, types::Value, Connection, OptionalExtension, Row};
use serde::{Deserialize, Serialize};
use std::str::FromStr;

const RESOLUTION_SELECT: &str =
    "SELECT space_id, resolution_key, from_cell_id, target_cell_id, relation_type, confidence, notes, review_status, updated_at FROM hg_accepted_resolutions";

const RESOLUTION_HISTORY_SELECT: &str =
    "SELECT history_id, event_kind, space_id, resolution_key, from_cell_id, target_cell_id, relation_type, confidence, notes, review_status, updated_at FROM hg_resolution_history";

/// Append-only history row capturing every accepted-resolution mutation (`upsert`, `remove`, or `migrated`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ResolutionHistoryEntry {
    /// Monotonic history identifier assigned by SQLite.
    pub history_id: i64,
    /// Mutation event kind (`upsert`, `remove`, or `migrated`).
    pub event_kind: String,
    /// Resolution payload recorded at this history event.
    pub resolution: AcceptedResolution,
}

/// Persistent domain-neutral review ledger entry recording a resolved relation
/// target for a cell within a space.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AcceptedResolution {
    /// Identifier of the owning space.
    pub space_id: Id,
    /// Stable unique key identifying this resolution within `space_id`.
    pub resolution_key: String,
    /// Source cell identifier for the resolved relation.
    pub from_cell_id: Id,
    /// Target cell identifier chosen by this resolution.
    pub target_cell_id: Id,
    /// Relation type associated with this resolution.
    pub relation_type: String,
    /// Validated confidence score for the resolution (`0.0..=1.0`).
    pub confidence: Confidence,
    /// Optional human or workflow review notes.
    pub notes: Option<String>,
    /// Review status of the resolution entry.
    pub review_status: ReviewStatus,
    /// Stable text timestamp recording when the entry was last updated (e.g. RFC 3339).
    pub updated_at: String,
}

impl AcceptedResolution {
    /// Creates an accepted resolution entry without optional notes.
    #[allow(clippy::too_many_arguments)]
    #[must_use]
    pub fn new(
        space_id: Id,
        resolution_key: impl Into<String>,
        from_cell_id: Id,
        target_cell_id: Id,
        relation_type: impl Into<String>,
        confidence: Confidence,
        review_status: ReviewStatus,
        updated_at: impl Into<String>,
    ) -> Self {
        Self {
            space_id,
            resolution_key: resolution_key.into(),
            from_cell_id,
            target_cell_id,
            relation_type: relation_type.into(),
            confidence,
            notes: None,
            review_status,
            updated_at: updated_at.into(),
        }
    }

    /// Attaches optional human or workflow review notes to this entry.
    #[must_use]
    pub fn with_notes(mut self, notes: impl Into<String>) -> Self {
        self.notes = Some(notes.into());
        self
    }
}

pub(crate) fn upsert_accepted_resolution(
    conn: &Connection,
    resolution: &AcceptedResolution,
) -> Result<()> {
    require_space_exists(conn, &resolution.space_id)?;
    let key = normalize_required("resolution_key", resolution.resolution_key.clone())?;
    let rel = normalize_required("relation_type", resolution.relation_type.clone())?;
    let updated_at = normalize_required("updated_at", resolution.updated_at.clone())?;
    let notes = match &resolution.notes {
        Some(raw) => Some(normalize_required("notes", raw.clone())?),
        None => None,
    };
    conn.prepare_cached(
        "INSERT INTO hg_accepted_resolutions
            (space_id, resolution_key, from_cell_id, target_cell_id, relation_type, confidence, notes, review_status, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
         ON CONFLICT(space_id, resolution_key) DO UPDATE SET
            from_cell_id = excluded.from_cell_id,
            target_cell_id = excluded.target_cell_id,
            relation_type = excluded.relation_type,
            confidence = excluded.confidence,
            notes = excluded.notes,
            review_status = excluded.review_status,
            updated_at = excluded.updated_at",
    )
    .map_err(|err| sql_err("upsert_accepted_resolution.prepare", err))?
    .execute(params![
        resolution.space_id.as_str(),
        key,
        resolution.from_cell_id.as_str(),
        resolution.target_cell_id.as_str(),
        rel,
        resolution.confidence.value(),
        notes,
        resolution.review_status.as_str(),
        updated_at,
    ])
    .map_err(|err| sql_err("upsert_accepted_resolution.exec", err))?;
    append_resolution_history(
        conn,
        "upsert",
        &AcceptedResolution {
            space_id: resolution.space_id.clone(),
            resolution_key: key,
            from_cell_id: resolution.from_cell_id.clone(),
            target_cell_id: resolution.target_cell_id.clone(),
            relation_type: rel,
            confidence: resolution.confidence,
            notes,
            review_status: resolution.review_status,
            updated_at,
        },
    )?;
    Ok(())
}

fn append_resolution_history(
    conn: &Connection,
    event_kind: &str,
    resolution: &AcceptedResolution,
) -> Result<()> {
    conn.prepare_cached(
        "INSERT INTO hg_resolution_history
            (space_id, resolution_key, event_kind, from_cell_id, target_cell_id, relation_type, confidence, notes, review_status, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
    )
    .map_err(|err| sql_err("append_resolution_history.prepare", err))?
    .execute(params![
        resolution.space_id.as_str(),
        resolution.resolution_key,
        event_kind,
        resolution.from_cell_id.as_str(),
        resolution.target_cell_id.as_str(),
        resolution.relation_type,
        resolution.confidence.value(),
        resolution.notes,
        resolution.review_status.as_str(),
        resolution.updated_at,
    ])
    .map_err(|err| sql_err("append_resolution_history.exec", err))?;
    Ok(())
}

pub(crate) fn remove_accepted_resolution(
    conn: &Connection,
    space_id: &Id,
    resolution_key: &str,
) -> Result<bool> {
    let key = normalize_required("resolution_key", resolution_key.to_owned())?;
    let existing = get_accepted_resolution(conn, space_id, &key)?;
    let deleted = conn
        .prepare_cached(
            "DELETE FROM hg_accepted_resolutions WHERE space_id = ?1 AND resolution_key = ?2",
        )
        .map_err(|err| sql_err("remove_accepted_resolution.prepare", err))?
        .execute(params![space_id.as_str(), key])
        .map_err(|err| sql_err("remove_accepted_resolution.exec", err))?;
    if deleted > 0 {
        if let Some(prev) = existing {
            append_resolution_history(conn, "remove", &prev)?;
        }
    }
    Ok(deleted > 0)
}

pub(crate) fn list_resolution_history(
    conn: &Connection,
    space_id: &Id,
    resolution_key: Option<&str>,
) -> Result<Vec<ResolutionHistoryEntry>> {
    let mut clauses = vec!["space_id = ?1".to_owned()];
    let mut args = vec![Value::Text(space_id.as_str().to_owned())];
    if let Some(raw_key) = resolution_key {
        let key = normalize_required("resolution_key", raw_key.to_owned())?;
        clauses.push("resolution_key = ?2".to_owned());
        args.push(Value::Text(key));
    }
    let sql = format!(
        "{RESOLUTION_HISTORY_SELECT} WHERE {} ORDER BY history_id ASC",
        clauses.join(" AND ")
    );
    let mut stmt = conn
        .prepare_cached(&sql)
        .map_err(|err| sql_err("list_resolution_history.prepare", err))?;
    let mut rows = stmt
        .query(rusqlite::params_from_iter(args))
        .map_err(|err| sql_err("list_resolution_history.query", err))?;
    let mut out = Vec::new();
    while let Some(row) = rows
        .next()
        .map_err(|err| sql_err("list_resolution_history.next", err))?
    {
        out.push(decode_resolution_history_row(row)?);
    }
    Ok(out)
}

fn decode_resolution_history_row(row: &Row<'_>) -> Result<ResolutionHistoryEntry> {
    let history_id: i64 = row
        .get(0)
        .map_err(|err| sql_err("res_hist.history_id", err))?;
    let event_kind: String = row
        .get(1)
        .map_err(|err| sql_err("res_hist.event_kind", err))?;
    let tuple: ResolutionTuple = (
        row.get(2)
            .map_err(|err| sql_err("res_hist.space_id", err))?,
        row.get(3).map_err(|err| sql_err("res_hist.key", err))?,
        row.get(4).map_err(|err| sql_err("res_hist.from", err))?,
        row.get(5).map_err(|err| sql_err("res_hist.target", err))?,
        row.get(6).map_err(|err| sql_err("res_hist.rel", err))?,
        row.get(7).map_err(|err| sql_err("res_hist.conf", err))?,
        row.get(8).map_err(|err| sql_err("res_hist.notes", err))?,
        row.get(9).map_err(|err| sql_err("res_hist.status", err))?,
        row.get(10)
            .map_err(|err| sql_err("res_hist.updated_at", err))?,
    );
    Ok(ResolutionHistoryEntry {
        history_id,
        event_kind,
        resolution: decode_resolution_tuple(tuple)?,
    })
}

pub(crate) fn get_accepted_resolution(
    conn: &Connection,
    space_id: &Id,
    resolution_key: &str,
) -> Result<Option<AcceptedResolution>> {
    let key = normalize_required("resolution_key", resolution_key.to_owned())?;
    let sql = format!("{RESOLUTION_SELECT} WHERE space_id = ?1 AND resolution_key = ?2");
    let mut stmt = conn
        .prepare_cached(&sql)
        .map_err(|err| sql_err("get_accepted_resolution.prepare", err))?;
    let row = stmt
        .query_row(params![space_id.as_str(), key], row_to_resolution_tuple)
        .optional()
        .map_err(|err| sql_err("get_accepted_resolution.query", err))?;
    match row {
        Some(tuple) => Ok(Some(decode_resolution_tuple(tuple)?)),
        None => Ok(None),
    }
}

pub(crate) fn list_accepted_resolutions(
    conn: &Connection,
    space_id: &Id,
    from_cell_id: Option<&Id>,
    relation_type: Option<&str>,
) -> Result<Vec<AcceptedResolution>> {
    let mut clauses = vec!["space_id = ?1".to_owned()];
    let mut args = vec![Value::Text(space_id.as_str().to_owned())];
    if let Some(cell_id) = from_cell_id {
        let idx = args.len() + 1;
        clauses.push(format!("from_cell_id = ?{idx}"));
        args.push(Value::Text(cell_id.as_str().to_owned()));
    }
    if let Some(rel) = relation_type {
        let idx = args.len() + 1;
        clauses.push(format!("relation_type = ?{idx}"));
        args.push(Value::Text(rel.to_owned()));
    }
    let sql = format!(
        "{RESOLUTION_SELECT} WHERE {} ORDER BY resolution_key",
        clauses.join(" AND ")
    );
    let mut stmt = conn
        .prepare_cached(&sql)
        .map_err(|err| sql_err("list_accepted_resolutions.prepare", err))?;
    let mut rows = stmt
        .query(rusqlite::params_from_iter(args))
        .map_err(|err| sql_err("list_accepted_resolutions.query", err))?;
    let mut out = Vec::new();
    while let Some(row) = rows
        .next()
        .map_err(|err| sql_err("list_accepted_resolutions.next", err))?
    {
        let tuple = row_to_resolution_tuple(row)
            .map_err(|err| sql_err("list_accepted_resolutions.row", err))?;
        out.push(decode_resolution_tuple(tuple)?);
    }
    Ok(out)
}

type ResolutionTuple = (
    String,
    String,
    String,
    String,
    String,
    f64,
    Option<String>,
    String,
    String,
);

fn row_to_resolution_tuple(row: &Row<'_>) -> rusqlite::Result<ResolutionTuple> {
    Ok((
        row.get(0)?,
        row.get(1)?,
        row.get(2)?,
        row.get(3)?,
        row.get(4)?,
        row.get(5)?,
        row.get(6)?,
        row.get(7)?,
        row.get(8)?,
    ))
}

fn decode_resolution_tuple(tuple: ResolutionTuple) -> Result<AcceptedResolution> {
    let (
        space_id,
        resolution_key,
        from_cell_id,
        target_cell_id,
        relation_type,
        confidence,
        notes,
        review_status,
        updated_at,
    ) = tuple;
    Ok(AcceptedResolution {
        space_id: Id::new(space_id)?,
        resolution_key,
        from_cell_id: Id::new(from_cell_id)?,
        target_cell_id: Id::new(target_cell_id)?,
        relation_type,
        confidence: Confidence::new(confidence)?,
        notes,
        review_status: ReviewStatus::from_str(&review_status)?,
        updated_at,
    })
}
