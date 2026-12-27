//! AI-friendly JSON CLI surface for pilot reasoning primitives.
//!
//! Provides `catalog`, `schema <primitive>`, and `primitive <name>` commands
//! with a unified, deduplicated response envelope, optional `--compact` mode,
//! and self-repairable JSON error diagnostics.

mod ai_project;
mod alg;
mod constraint_voi;
mod geo;
mod geo_spectral;
mod logic;
mod opt;
mod schemas;
mod schemas_alg;
mod schemas_geo;
mod schemas_opt;
mod schemas_output;
mod schemas_output_more;
mod schemas_ver;
pub(crate) mod session_cli;
mod space_input;
mod ver;
mod ver_graph;

use crate::{cli_error::CliError, command::Command};
use serde::{de::DeserializeOwned, Serialize};
use serde_json::{json, Value};
use std::{
    fs,
    io::{self, Read},
    path::Path,
};

pub(crate) const CATALOG_SCHEMA_ID: &str = "highergraphen.primitive.catalog.v1";
pub(crate) const ENVELOPE_SCHEMA_ID: &str = "highergraphen.primitive.envelope.v1";
pub(crate) const ERROR_SCHEMA_ID: &str = "highergraphen.primitive.error.v1";

pub(crate) const PILOT_PRIMITIVES: &[&str] = &[
    "sat",
    "argumentation",
    "ontology",
    "deontic",
    "constraint",
    "voi",
    "topology",
    "dowker",
    "curvature",
    "transport",
    "sheaf",
    "spectral",
    "gluing",
    "semiring",
    "tropical",
    "order",
    "fca",
    "egraph",
    "dbsp",
    "petri",
    "game",
    "abstract_interpretation",
    "model_checking",
    "slicing",
    "graph_analytics",
    "causal",
    "prover",
    "optimization",
    "mdl",
    "projection",
];

#[derive(Debug, Serialize)]
pub(crate) struct PrimitiveEnvelope {
    pub(crate) schema: &'static str,
    pub(crate) primitive: &'static str,
    pub(crate) mode: &'static str,
    pub(crate) status: &'static str,
    pub(crate) proof_determinism: &'static str,
    pub(crate) candidate_review_status: &'static str,
    pub(crate) summary: String,
    pub(crate) result: Value,
    pub(crate) obstructions: Vec<Value>,
    pub(crate) unreviewed_candidates: Vec<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) information_loss: Option<Value>,
}

impl PrimitiveEnvelope {
    pub(crate) fn new(
        primitive: &'static str,
        mode: &'static str,
        status: &'static str,
        proof_determinism: &'static str,
        summary: impl Into<String>,
        result: Value,
    ) -> Self {
        Self {
            schema: ENVELOPE_SCHEMA_ID,
            primitive,
            mode,
            status,
            proof_determinism,
            candidate_review_status: "none",
            summary: summary.into(),
            result,
            obstructions: Vec::new(),
            unreviewed_candidates: Vec::new(),
            information_loss: None,
        }
    }

    pub(crate) fn with_obstructions(mut self, obstructions: Vec<Value>) -> Self {
        self.obstructions = obstructions
            .into_iter()
            .map(clean_obstruction_value)
            .collect();
        if !self.obstructions.is_empty() {
            self.candidate_review_status = "unreviewed";
        }
        self
    }

    pub(crate) fn with_unreviewed(mut self, candidates: Vec<Value>) -> Self {
        self.unreviewed_candidates = candidates;
        if !self.unreviewed_candidates.is_empty() {
            self.candidate_review_status = "unreviewed";
        }
        self
    }

    pub(crate) fn with_information_loss(mut self, omitted_fields: Vec<&'static str>) -> Self {
        if !omitted_fields.is_empty() {
            self.information_loss = Some(json!({
                "compact": true,
                "omitted_fields": omitted_fields,
            }));
        }
        self
    }
}

pub(crate) fn dispatch(command: &Command) -> Result<String, CliError> {
    match command {
        Command::Session {
            db,
            session_id,
            input,
            ..
        } => session_cli::run_session(db, session_id, input.as_deref()),
        Command::Catalog { .. } => run_catalog(),
        Command::Schema { primitive, .. } => run_schema(primitive),
        Command::PrimitiveRun {
            primitive,
            input,
            compact,
            ai_agent,
            max_tokens,
            max_items,
            ..
        } => {
            if *ai_agent {
                run_primitive_ai_agent(
                    primitive,
                    input.as_deref(),
                    *compact || *ai_agent,
                    *max_tokens,
                    *max_items,
                )
            } else {
                run_primitive(primitive, input.as_deref(), *compact)
            }
        }
        _ => unreachable!("non-primitive command passed to primitive::dispatch"),
    }
}

pub(crate) fn catalog_value() -> Value {
    schemas::catalog_json()
}

pub(crate) fn schema_value(name: &str) -> Option<Value> {
    schemas::schema_for(name)
}

pub(crate) fn run_catalog() -> Result<String, CliError> {
    let payload = catalog_value();
    serialize_value(&payload, "catalog")
}

pub(crate) fn run_schema(name: &str) -> Result<String, CliError> {
    let payload = schema_value(name).ok_or_else(|| {
        primitive_error(
            name,
            "unknown_primitive",
            format!("unknown primitive {name:?}"),
            None,
            format!(
                "supported primitives: {}; run `highergraphen catalog --format json`",
                PILOT_PRIMITIVES.join(", ")
            ),
        )
    })?;
    serialize_value(&payload, name)
}

pub(crate) fn run_primitive(
    name: &str,
    input: Option<&Path>,
    compact: bool,
) -> Result<String, CliError> {
    let envelope = execute_primitive(name, input, compact)?;
    let value = to_json_value(name, &envelope)?;
    serialize_value(&value, name)
}

pub(crate) fn run_primitive_from_value(
    name: &str,
    input: &Value,
    compact: bool,
    ai_agent: bool,
    max_tokens: Option<usize>,
    max_items: Option<usize>,
) -> Result<String, CliError> {
    let raw = serde_json::to_string(input).map_err(|error| {
        primitive_error(
            name,
            "invalid_input_json",
            error.to_string(),
            None,
            format!("pass a JSON object matching `highergraphen schema {name}`"),
        )
    })?;
    let envelope = execute_primitive_raw(name, &raw, compact || ai_agent)?;
    let value = if ai_agent {
        let budget = higher_graphen_projection::AiAgentBudget {
            max_tokens,
            max_items,
        };
        let projected = ai_project::project_envelope(&envelope, &budget)?;
        to_json_value(name, &projected)?
    } else {
        to_json_value(name, &envelope)?
    };
    serialize_value(&value, name)
}

fn run_primitive_ai_agent(
    name: &str,
    input: Option<&Path>,
    compact: bool,
    max_tokens: Option<usize>,
    max_items: Option<usize>,
) -> Result<String, CliError> {
    let envelope = execute_primitive(name, input, compact)?;
    let budget = higher_graphen_projection::AiAgentBudget {
        max_tokens,
        max_items,
    };
    let projected = ai_project::project_envelope(&envelope, &budget)?;
    let value = to_json_value(name, &projected)?;
    serialize_value(&value, name)
}

fn execute_primitive(
    name: &str,
    input: Option<&Path>,
    compact: bool,
) -> Result<PrimitiveEnvelope, CliError> {
    let raw = read_input_text(name, input)?;
    execute_primitive_raw(name, &raw, compact)
}

pub(crate) fn execute_primitive_raw(
    name: &str,
    raw: &str,
    compact: bool,
) -> Result<PrimitiveEnvelope, CliError> {
    if !PILOT_PRIMITIVES.contains(&name) {
        return Err(primitive_error(
            name,
            "unknown_primitive",
            format!("unknown primitive {name:?}"),
            None,
            format!(
                "supported primitives: {}; run `highergraphen catalog --format json`",
                PILOT_PRIMITIVES.join(", ")
            ),
        ));
    }

    match name {
        "sat" => logic::run_sat(raw, compact),
        "argumentation" => logic::run_argumentation(raw, compact),
        "ontology" => logic::run_ontology(raw, compact),
        "deontic" => logic::run_deontic(raw, compact),
        "constraint" => constraint_voi::run_constraint(raw, compact),
        "voi" => constraint_voi::run_voi(raw, compact),
        "topology" => geo::run_topology(raw, compact),
        "dowker" => geo::run_dowker(raw, compact),
        "curvature" => geo::run_curvature(raw, compact),
        "transport" => geo::run_transport(raw, compact),
        "sheaf" => geo::run_sheaf(raw, compact),
        "spectral" => geo_spectral::run_spectral(raw, compact),
        "gluing" => geo_spectral::run_gluing(raw, compact),
        "semiring" => alg::run_semiring(raw, compact),
        "tropical" => alg::run_tropical(raw, compact),
        "order" => alg::run_order(raw, compact),
        "fca" => alg::run_fca(raw, compact),
        "egraph" => alg::run_egraph(raw, compact),
        "dbsp" => alg::run_dbsp(raw, compact),
        "petri" => ver::run_petri(raw, compact),
        "game" => ver::run_game(raw, compact),
        "abstract_interpretation" => ver::run_abstract_interpretation(raw, compact),
        "model_checking" => ver::run_model_checking(raw, compact),
        "slicing" => ver_graph::run_slicing(raw, compact),
        "graph_analytics" => ver_graph::run_graph_analytics(raw, compact),
        "causal" => opt::run_causal(raw, compact),
        "prover" => opt::run_prover(raw, compact),
        "optimization" => opt::run_optimization(raw, compact),
        "mdl" => opt::run_mdl(raw, compact),
        "projection" => opt::run_projection(raw, compact),
        _ => unreachable!("checked against PILOT_PRIMITIVES"),
    }
}

pub(crate) fn parse_input<T: DeserializeOwned>(primitive: &str, raw: &str) -> Result<T, CliError> {
    serde_json::from_str(raw).map_err(|error| {
        let message = error.to_string();
        let field_path = extract_field_path(&message);
        primitive_error(
            primitive,
            "invalid_input_json",
            message,
            field_path,
            format!(
                "check required fields and types via `highergraphen schema {primitive}` (unknown fields are rejected)"
            ),
        )
    })
}

pub(crate) fn domain_error(primitive: &str, message: impl Into<String>) -> CliError {
    let message = message.into();
    primitive_error(
        primitive,
        "domain_validation_error",
        message,
        None,
        format!("verify IDs, bounds, and constraints against `highergraphen schema {primitive}`"),
    )
}

pub(crate) fn primitive_error(
    primitive: &str,
    error_code: &str,
    message: impl Into<String>,
    field_path: Option<String>,
    hint: impl Into<String>,
) -> CliError {
    let mut payload = json!({
        "schema": ERROR_SCHEMA_ID,
        "error_code": error_code,
        "primitive": primitive,
        "message": message.into(),
        "hint": hint.into(),
        "schema_command": format!("highergraphen schema {primitive}"),
    });
    if let (Some(path), Some(obj)) = (field_path, payload.as_object_mut()) {
        obj.insert("field_path".to_owned(), Value::String(path));
    }
    CliError::PrimitiveJson(payload.to_string())
}

pub(crate) fn to_json_value<T: Serialize>(primitive: &str, value: &T) -> Result<Value, CliError> {
    serde_json::to_value(value).map_err(|error| {
        primitive_error(
            primitive,
            "serialization_error",
            error.to_string(),
            None,
            "internal serialization failed",
        )
    })
}

pub(crate) fn to_value_vec<T: Serialize>(
    primitive: &str,
    items: &[T],
) -> Result<Vec<Value>, CliError> {
    items
        .iter()
        .map(|item| to_json_value(primitive, item))
        .collect()
}

pub(crate) fn strip_object_field(value: &mut Value, field: &str) -> bool {
    value
        .as_object_mut()
        .and_then(|obj| obj.remove(field))
        .is_some()
}

pub(crate) fn strip_empty_arrays_and_objects(value: &mut Value, omitted: &mut Vec<&'static str>) {
    let Some(obj) = value.as_object_mut() else {
        return;
    };
    let removable = [
        "admissible_extensions",
        "complete_extensions",
        "preferred_extensions",
        "stable_extensions",
        "individual_types",
    ];
    for key in removable {
        if let Some(entry) = obj.get(key) {
            let empty_arr = entry.as_array().is_some_and(Vec::is_empty);
            let empty_obj = entry.as_object().is_some_and(serde_json::Map::is_empty);
            if empty_arr || empty_obj {
                obj.remove(key);
                omitted.push(key);
            }
        }
    }
}

fn clean_obstruction_value(mut value: Value) -> Value {
    if let Some(obj) = value.as_object_mut() {
        for key in [
            "location_cell_ids",
            "location_context_ids",
            "related_morphisms",
        ] {
            let is_empty = obj
                .get(key)
                .and_then(Value::as_array)
                .is_some_and(Vec::is_empty);
            if is_empty {
                obj.remove(key);
            }
        }
    }
    value
}

fn extract_field_path(message: &str) -> Option<String> {
    for marker in ["unknown field `", "missing field `"] {
        if let Some(rest) = message.split(marker).nth(1) {
            if let Some(field) = rest.split('`').next() {
                if !field.is_empty() {
                    return Some(field.to_owned());
                }
            }
        }
    }
    None
}

pub(crate) fn read_input_text(primitive: &str, input: Option<&Path>) -> Result<String, CliError> {
    match input {
        None => read_stdin(primitive),
        Some(path) if path.as_os_str() == "-" => read_stdin(primitive),
        Some(path) => fs::read_to_string(path).map_err(|error| {
            primitive_error(
                primitive,
                "input_read_error",
                format!("failed to read {}: {error}", path.display()),
                None,
                "pass a readable file path via --input <path>, or omit --input to read JSON from stdin",
            )
        }),
    }
}

fn read_stdin(primitive: &str) -> Result<String, CliError> {
    let mut buffer = String::new();
    io::stdin().read_to_string(&mut buffer).map_err(|error| {
        primitive_error(
            primitive,
            "stdin_read_error",
            format!("failed to read stdin: {error}"),
            None,
            "pipe valid UTF-8 JSON into stdin or pass --input <path>",
        )
    })?;
    Ok(buffer)
}

pub(crate) fn serialize_value(value: &Value, primitive: &str) -> Result<String, CliError> {
    serde_json::to_string_pretty(value).map_err(|error| {
        primitive_error(
            primitive,
            "serialization_error",
            error.to_string(),
            None,
            "internal serialization failed",
        )
    })
}
