//! Lossless row <-> HigherGraphen value encoding and error mapping helpers.

use higher_graphen_core::{CoreError, Id, Provenance, Result};
use higher_graphen_structure::space::{
    Cell, Complex, ComplexType, Incidence, IncidenceOrientation,
};
use rusqlite::Row;
use serde::{de::DeserializeOwned, Serialize};

pub(crate) type ProvenanceColumns = (Option<String>, Option<String>, Option<f64>, Option<String>);

pub(crate) fn sql_err(operation: &str, err: rusqlite::Error) -> CoreError {
    CoreError::storage_failure(operation, err.to_string())
}

pub(crate) fn json_err(operation: &str, err: serde_json::Error) -> CoreError {
    CoreError::storage_failure(operation, err.to_string())
}

pub(crate) fn malformed(field: &str, reason: impl Into<String>) -> CoreError {
    CoreError::MalformedField {
        field: field.to_owned(),
        reason: reason.into(),
    }
}

pub(crate) fn to_json<T: Serialize>(operation: &str, value: &T) -> Result<String> {
    serde_json::to_string(value).map_err(|err| json_err(operation, err))
}

pub(crate) fn from_json<T: DeserializeOwned>(operation: &str, raw: &str) -> Result<T> {
    serde_json::from_str(raw).map_err(|err| json_err(operation, err))
}

pub(crate) fn encode_provenance(provenance: Option<&Provenance>) -> Result<ProvenanceColumns> {
    let Some(prov) = provenance else {
        return Ok((None, None, None, None));
    };
    let json = to_json("encode_provenance", prov)?;
    Ok((
        prov.source.uri.clone(),
        prov.source.source_local_id.clone(),
        Some(prov.confidence.value()),
        Some(json),
    ))
}

pub(crate) fn decode_provenance(raw: Option<String>) -> Result<Option<Provenance>> {
    match raw {
        Some(json) => Ok(Some(from_json("decode_provenance", &json)?)),
        None => Ok(None),
    }
}

pub(crate) fn encode_orientation(orientation: IncidenceOrientation) -> &'static str {
    match orientation {
        IncidenceOrientation::Directed => "directed",
        IncidenceOrientation::Undirected => "undirected",
    }
}

pub(crate) fn decode_orientation(raw: &str) -> Result<IncidenceOrientation> {
    match raw {
        "directed" => Ok(IncidenceOrientation::Directed),
        "undirected" => Ok(IncidenceOrientation::Undirected),
        other => Err(CoreError::storage_failure(
            "decode_orientation",
            format!("unknown orientation {other:?}"),
        )),
    }
}

pub(crate) fn row_to_cell(row: &Row<'_>) -> Result<Cell> {
    let cell_id: String = row.get(0).map_err(|err| sql_err("read_cell.id", err))?;
    let space_id: String = row.get(1).map_err(|err| sql_err("read_cell.space", err))?;
    let dimension: u32 = row.get(2).map_err(|err| sql_err("read_cell.dim", err))?;
    let cell_type: String = row.get(3).map_err(|err| sql_err("read_cell.type", err))?;
    let label: Option<String> = row.get(4).map_err(|err| sql_err("read_cell.label", err))?;
    let prov_raw: Option<String> = row.get(5).map_err(|err| sql_err("read_cell.prov", err))?;
    let bnd_raw: String = row.get(6).map_err(|err| sql_err("read_cell.bnd", err))?;
    let cob_raw: String = row.get(7).map_err(|err| sql_err("read_cell.cob", err))?;
    let ctx_raw: String = row.get(8).map_err(|err| sql_err("read_cell.ctx", err))?;
    Ok(Cell {
        id: Id::new(cell_id)?,
        space_id: Id::new(space_id)?,
        dimension,
        cell_type,
        label,
        boundary: from_json("read_cell.boundary", &bnd_raw)?,
        coboundary: from_json("read_cell.coboundary", &cob_raw)?,
        context_ids: from_json("read_cell.contexts", &ctx_raw)?,
        provenance: decode_provenance(prov_raw)?,
    })
}

pub(crate) fn row_to_incidence(row: &Row<'_>) -> Result<Incidence> {
    let inc_id: String = row.get(0).map_err(|err| sql_err("read_inc.id", err))?;
    let space_id: String = row.get(1).map_err(|err| sql_err("read_inc.space", err))?;
    let from_id: String = row.get(2).map_err(|err| sql_err("read_inc.from", err))?;
    let to_id: String = row.get(3).map_err(|err| sql_err("read_inc.to", err))?;
    let relation_type: String = row.get(4).map_err(|err| sql_err("read_inc.rel", err))?;
    let orient_raw: String = row.get(5).map_err(|err| sql_err("read_inc.orient", err))?;
    let weight: Option<f64> = row.get(6).map_err(|err| sql_err("read_inc.weight", err))?;
    let prov_raw: Option<String> = row.get(7).map_err(|err| sql_err("read_inc.prov", err))?;
    Ok(Incidence {
        id: Id::new(inc_id)?,
        space_id: Id::new(space_id)?,
        from_cell_id: Id::new(from_id)?,
        to_cell_id: Id::new(to_id)?,
        relation_type,
        orientation: decode_orientation(&orient_raw)?,
        weight,
        provenance: decode_provenance(prov_raw)?,
    })
}

pub(crate) fn row_to_complex(row: &Row<'_>) -> Result<Complex> {
    let id: String = row.get(0).map_err(|err| sql_err("read_cx.id", err))?;
    let space_id: String = row.get(1).map_err(|err| sql_err("read_cx.space", err))?;
    let name: String = row.get(2).map_err(|err| sql_err("read_cx.name", err))?;
    let type_raw: String = row.get(3).map_err(|err| sql_err("read_cx.type", err))?;
    let max_dimension: u32 = row.get(4).map_err(|err| sql_err("read_cx.max_dim", err))?;
    let cells_raw: String = row.get(5).map_err(|err| sql_err("read_cx.cells", err))?;
    let incs_raw: String = row.get(6).map_err(|err| sql_err("read_cx.incs", err))?;
    let complex_type: ComplexType = from_json("read_cx.complex_type", &type_raw)?;
    Ok(Complex {
        id: Id::new(id)?,
        space_id: Id::new(space_id)?,
        name,
        cell_ids: from_json("read_cx.cell_ids", &cells_raw)?,
        incidence_ids: from_json("read_cx.incidence_ids", &incs_raw)?,
        max_dimension,
        complex_type,
    })
}

pub(crate) fn push_unique(ids: &mut Vec<Id>, id: Id) {
    if !ids.contains(&id) {
        ids.push(id);
    }
}

pub(crate) fn unique_ids(ids: impl IntoIterator<Item = Id>) -> Vec<Id> {
    let mut out = Vec::new();
    for id in ids {
        push_unique(&mut out, id);
    }
    out
}

pub(crate) fn normalize_required(field: &str, value: String) -> Result<String> {
    let normalized = value.trim().to_owned();
    if normalized.is_empty() {
        Err(malformed(field, "value must not be empty after trimming"))
    } else {
        Ok(normalized)
    }
}
