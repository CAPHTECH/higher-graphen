//! Domain-neutral persistent evidence ledger stored in `hg_evidence`.

use crate::codec::{from_json, normalize_required, sql_err, to_json};
use crate::read::require_space_exists;
use higher_graphen_core::{Confidence, Id, Result, ReviewStatus};
use higher_graphen_evidence::ledger::{
    EvidenceQuery, EvidenceVerdict, LedgerEvidenceRecord, VerificationScope, Watermark,
};
use rusqlite::{params, types::Value, Connection, OptionalExtension, Row};
use std::str::FromStr;

const EVIDENCE_SELECT: &str = "SELECT space_id, evidence_id, kind, subject_cell_id, target_cell_id, verdict, scope, confidence, observation_count, review_status, source_uri, recorded_at, watermarks_json, propagation_scopes_json, witness_json FROM hg_evidence";

pub(crate) fn upsert_evidence(conn: &Connection, record: &LedgerEvidenceRecord) -> Result<()> {
    require_space_exists(conn, &record.space_id)?;
    record.validate()?;
    write_evidence_row(conn, record)
}

pub(crate) fn upsert_evidence_batch(
    conn: &Connection,
    records: &[LedgerEvidenceRecord],
) -> Result<()> {
    let mut validated_spaces = std::collections::BTreeSet::new();
    for record in records {
        if validated_spaces.insert(record.space_id.clone()) {
            require_space_exists(conn, &record.space_id)?;
        }
        record.validate()?;
        write_evidence_row(conn, record)?;
    }
    Ok(())
}

fn write_evidence_row(conn: &Connection, rec: &LedgerEvidenceRecord) -> Result<()> {
    let wm_json = to_json("upsert_evidence.watermarks", &rec.watermarks)?;
    let prop_json = to_json("upsert_evidence.scopes", &rec.propagation_scopes)?;
    let obs_count = rec.observation_count.map(|c| c as i64);
    let mut stmt = conn
        .prepare_cached(
            "INSERT INTO hg_evidence (
                space_id, evidence_id, kind, subject_cell_id, target_cell_id,
                verdict, scope, confidence, observation_count, review_status,
                source_uri, recorded_at, watermarks_json, propagation_scopes_json, witness_json
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)
             ON CONFLICT(space_id, evidence_id) DO UPDATE SET
                kind = excluded.kind,
                subject_cell_id = excluded.subject_cell_id,
                target_cell_id = excluded.target_cell_id,
                verdict = excluded.verdict,
                scope = excluded.scope,
                confidence = excluded.confidence,
                observation_count = excluded.observation_count,
                review_status = excluded.review_status,
                source_uri = excluded.source_uri,
                recorded_at = excluded.recorded_at,
                watermarks_json = excluded.watermarks_json,
                propagation_scopes_json = excluded.propagation_scopes_json,
                witness_json = excluded.witness_json",
        )
        .map_err(|err| sql_err("upsert_evidence.prepare", err))?;
    stmt.execute(params![
        rec.space_id.as_str(),
        rec.evidence_id.trim(),
        rec.kind.trim(),
        rec.subject_cell_id.as_str(),
        rec.target_cell_id.as_ref().map(Id::as_str),
        rec.verdict.as_str(),
        rec.scope.as_str(),
        rec.confidence.value(),
        obs_count,
        rec.review_status.as_str(),
        rec.source_uri.trim(),
        rec.recorded_at,
        wm_json,
        prop_json,
        rec.witness_json.as_deref(),
    ])
    .map_err(|err| sql_err("upsert_evidence.exec", err))?;
    Ok(())
}

pub(crate) fn remove_evidence(conn: &Connection, space_id: &Id, evidence_id: &str) -> Result<bool> {
    let eid = normalize_required("evidence_id", evidence_id.to_owned())?;
    let deleted = conn
        .prepare_cached("DELETE FROM hg_evidence WHERE space_id = ?1 AND evidence_id = ?2")
        .map_err(|err| sql_err("remove_evidence.prepare", err))?
        .execute(params![space_id.as_str(), eid])
        .map_err(|err| sql_err("remove_evidence.exec", err))?;
    Ok(deleted > 0)
}

pub(crate) fn remove_evidence_by_kind(
    conn: &Connection,
    space_id: &Id,
    kind: &str,
) -> Result<usize> {
    let k = normalize_required("kind", kind.to_owned())?;
    let deleted = conn
        .prepare_cached("DELETE FROM hg_evidence WHERE space_id = ?1 AND kind = ?2")
        .map_err(|err| sql_err("remove_evidence_by_kind.prepare", err))?
        .execute(params![space_id.as_str(), k])
        .map_err(|err| sql_err("remove_evidence_by_kind.exec", err))?;
    Ok(deleted)
}

pub(crate) fn count_evidence(conn: &Connection, space_id: &Id) -> Result<usize> {
    let count: i64 = conn
        .prepare_cached("SELECT COUNT(*) FROM hg_evidence WHERE space_id = ?1")
        .map_err(|err| sql_err("count_evidence.prepare", err))?
        .query_row(params![space_id.as_str()], |r| r.get(0))
        .map_err(|err| sql_err("count_evidence.query", err))?;
    Ok(count.max(0) as usize)
}

pub(crate) fn get_evidence(
    conn: &Connection,
    space_id: &Id,
    evidence_id: &str,
) -> Result<Option<LedgerEvidenceRecord>> {
    let eid = normalize_required("evidence_id", evidence_id.to_owned())?;
    let sql = format!("{EVIDENCE_SELECT} WHERE space_id = ?1 AND evidence_id = ?2");
    let mut stmt = conn
        .prepare_cached(&sql)
        .map_err(|err| sql_err("get_evidence.prepare", err))?;
    let row = stmt
        .query_row(params![space_id.as_str(), eid], row_to_tuple)
        .optional()
        .map_err(|err| sql_err("get_evidence.query", err))?;
    match row {
        Some(t) => Ok(Some(decode_tuple(t)?)),
        None => Ok(None),
    }
}

pub(crate) fn list_evidence(
    conn: &Connection,
    space_id: &Id,
    query: &EvidenceQuery,
) -> Result<Vec<LedgerEvidenceRecord>> {
    let (sql, args) = build_list_query(space_id, query);
    let mut stmt = conn
        .prepare_cached(&sql)
        .map_err(|err| sql_err("list_evidence.prepare", err))?;
    let mut rows = stmt
        .query(rusqlite::params_from_iter(args))
        .map_err(|err| sql_err("list_evidence.query", err))?;
    let mut out = Vec::new();
    while let Some(row) = rows
        .next()
        .map_err(|err| sql_err("list_evidence.next", err))?
    {
        let tuple = row_to_tuple(row).map_err(|err| sql_err("list_evidence.row", err))?;
        out.push(decode_tuple(tuple)?);
    }
    Ok(out)
}

fn build_list_query(space_id: &Id, query: &EvidenceQuery) -> (String, Vec<Value>) {
    let mut clauses = vec!["space_id = ?1".to_owned()];
    let mut args = vec![Value::Text(space_id.as_str().to_owned())];
    if let Some(ref kind) = query.kind {
        let idx = args.len() + 1;
        clauses.push(format!("kind = ?{idx}"));
        args.push(Value::Text(kind.clone()));
    }
    if let Some(ref subj) = query.subject_cell_id {
        let idx = args.len() + 1;
        clauses.push(format!("subject_cell_id = ?{idx}"));
        args.push(Value::Text(subj.as_str().to_owned()));
    }
    if let Some(verdict) = query.verdict {
        let idx = args.len() + 1;
        clauses.push(format!("verdict = ?{idx}"));
        args.push(Value::Text(verdict.as_str().to_owned()));
    }
    if let Some(scope) = query.scope {
        let idx = args.len() + 1;
        clauses.push(format!("scope = ?{idx}"));
        args.push(Value::Text(scope.as_str().to_owned()));
    }
    let sql = format!(
        "{EVIDENCE_SELECT} WHERE {} ORDER BY evidence_id",
        clauses.join(" AND ")
    );
    (sql, args)
}

struct RawEvidenceRow {
    space_id: String,
    evidence_id: String,
    kind: String,
    subject_cell_id: String,
    target_cell_id: Option<String>,
    verdict: String,
    scope: String,
    confidence: f64,
    observation_count: Option<i64>,
    review_status: String,
    source_uri: String,
    recorded_at: i64,
    watermarks_json: String,
    propagation_scopes_json: String,
    witness_json: Option<String>,
}

fn row_to_tuple(row: &Row<'_>) -> rusqlite::Result<RawEvidenceRow> {
    Ok(RawEvidenceRow {
        space_id: row.get(0)?,
        evidence_id: row.get(1)?,
        kind: row.get(2)?,
        subject_cell_id: row.get(3)?,
        target_cell_id: row.get(4)?,
        verdict: row.get(5)?,
        scope: row.get(6)?,
        confidence: row.get(7)?,
        observation_count: row.get(8)?,
        review_status: row.get(9)?,
        source_uri: row.get(10)?,
        recorded_at: row.get(11)?,
        watermarks_json: row.get(12)?,
        propagation_scopes_json: row.get(13)?,
        witness_json: row.get(14)?,
    })
}

fn decode_tuple(raw: RawEvidenceRow) -> Result<LedgerEvidenceRecord> {
    let target_cell_id = raw.target_cell_id.map(Id::new).transpose()?;
    let watermarks: Vec<Watermark> = from_json("decode_evidence.watermarks", &raw.watermarks_json)?;
    let propagation_scopes: Vec<Id> =
        from_json("decode_evidence.scopes", &raw.propagation_scopes_json)?;
    let rec = LedgerEvidenceRecord {
        evidence_id: raw.evidence_id,
        space_id: Id::new(raw.space_id)?,
        kind: raw.kind,
        subject_cell_id: Id::new(raw.subject_cell_id)?,
        target_cell_id,
        verdict: EvidenceVerdict::from_str(&raw.verdict)?,
        scope: VerificationScope::from_str(&raw.scope)?,
        confidence: Confidence::new(raw.confidence)?,
        observation_count: raw.observation_count.map(|c| c.max(0) as u64),
        review_status: ReviewStatus::from_str(&raw.review_status)?,
        source_uri: raw.source_uri,
        recorded_at: raw.recorded_at,
        watermarks,
        propagation_scopes,
        witness_json: raw.witness_json,
    };
    rec.validate()?;
    Ok(rec)
}
