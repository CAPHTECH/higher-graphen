//! MCP tool definitions and execution dispatch for all 30 primitives,
//! catalog/schema inspection, stateful SQLite sessions, and workflows.

use crate::{
    cli_error::CliError,
    primitive::{
        catalog_value, run_primitive_from_value, schema_value, session_cli, ERROR_SCHEMA_ID,
        PILOT_PRIMITIVES,
    },
};
use higher_graphen_runtime::run_architecture_direct_db_access_smoke;
use serde_json::{json, Map, Value};
use std::path::Path;

const ERR_INVALID_PARAMS: i64 = -32602;
const MAX_TOOL_OUTPUT_BYTES: usize = 512 * 1024;
const PRIMITIVE_TOOL_PREFIX: &str = "hg_";

pub(super) fn list_tools() -> Vec<Value> {
    let mut tools = Vec::with_capacity(4 + PILOT_PRIMITIVES.len());
    tools.push(tool_catalog());
    tools.push(tool_schema());
    tools.push(tool_session());
    tools.push(tool_workflow());
    let catalog = catalog_value();
    if let Some(entries) = catalog.get("primitives").and_then(Value::as_array) {
        for entry in entries {
            if let Some(tool) = tool_from_catalog_entry(entry) {
                tools.push(tool);
            }
        }
    }
    tools
}

pub(super) fn call_tool(name: &str, arguments: Value) -> Result<Value, (i64, String)> {
    match name {
        "hg_catalog" => Ok(exec_catalog()),
        "hg_schema" => Ok(exec_schema(&arguments)),
        "hg_session" => Ok(exec_session(&arguments)),
        "hg_workflow" => Ok(exec_workflow(&arguments)),
        other => {
            if let Some(primitive) = other.strip_prefix(PRIMITIVE_TOOL_PREFIX) {
                if PILOT_PRIMITIVES.contains(&primitive) {
                    return Ok(exec_primitive(primitive, &arguments));
                }
            }
            Err((
                ERR_INVALID_PARAMS,
                format!("unknown tool {name:?}; call tools/list"),
            ))
        }
    }
}

fn tool_catalog() -> Value {
    json!({
        "name": "hg_catalog",
        "description": "List all 30 deterministic HigherGraphen mathematical and formal-verification primitives with categories, modes, and summaries.",
        "inputSchema": {
            "type": "object",
            "properties": {},
            "additionalProperties": false
        }
    })
}

fn tool_schema() -> Value {
    json!({
        "name": "hg_schema",
        "description": "Return the input contract, notes, and runnable example_input for a HigherGraphen primitive.",
        "inputSchema": {
            "type": "object",
            "required": ["primitive"],
            "additionalProperties": false,
            "properties": {
                "primitive": {
                    "type": "string",
                    "enum": PILOT_PRIMITIVES,
                    "description": "Target primitive name."
                }
            }
        }
    })
}

fn tool_session() -> Value {
    json!({
        "name": "hg_session",
        "description": "Run a SQLite-backed stateful reasoning session operation (create, assert [with optional expected_seq CAS], branch, verify, ask_voi, revise, review, diff, rollback, export, resolution_history, evidence_history). Assertions remain review_status='unreviewed' until explicitly reviewed.",
        "inputSchema": {
            "type": "object",
            "required": ["db", "session_id", "op"],
            "additionalProperties": false,
            "properties": {
                "db": { "type": "string", "description": "Path to SQLite session database." },
                "session_id": { "type": "string", "description": "Logical session identifier." },
                "op": { "type": "object", "description": "Session operation object containing 'op' tag and operation fields." }
            }
        }
    })
}

fn tool_workflow() -> Value {
    json!({
        "name": "hg_workflow",
        "description": "Run a built-in deterministic HigherGraphen workflow report in memory.",
        "inputSchema": {
            "type": "object",
            "required": ["workflow"],
            "additionalProperties": false,
            "properties": {
                "workflow": {
                    "type": "string",
                    "enum": ["architecture_smoke"],
                    "description": "Workflow identifier."
                }
            }
        }
    })
}

fn tool_from_catalog_entry(entry: &Value) -> Option<Value> {
    let name = entry.get("name")?.as_str()?;
    let category = entry.get("category").and_then(Value::as_str).unwrap_or("");
    let summary = entry.get("summary").and_then(Value::as_str).unwrap_or("");
    let modes = entry
        .get("modes")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(", ")
        })
        .unwrap_or_default();
    Some(json!({
        "name": format!("{PRIMITIVE_TOOL_PREFIX}{name}"),
        "description": format!("[{category}] {summary} (modes: {modes}). Call hg_schema or read highergraphen://schemas/{name} for example_input."),
        "inputSchema": {
            "type": "object",
            "required": ["input"],
            "additionalProperties": false,
            "properties": {
                "input": {
                    "type": "object",
                    "description": format!("Input payload for primitive '{name}'.")
                },
                "compact": {
                    "type": "boolean",
                    "description": "Omit verbose collections and record omitted fields in information_loss."
                },
                "audience": {
                    "type": "string",
                    "enum": ["ai_agent"],
                    "description": "Project output into token-budgeted AiAgentActionProjection."
                },
                "max_tokens": { "type": "integer", "minimum": 1 },
                "max_items": { "type": "integer", "minimum": 1 }
            }
        }
    }))
}

fn exec_catalog() -> Value {
    match serde_json::to_string_pretty(&catalog_value()) {
        Ok(text) => tool_ok("catalog", text),
        Err(error) => tool_err("catalog", "serialization_error", error.to_string(), None),
    }
}

fn exec_schema(arguments: &Value) -> Value {
    let Some(primitive) = arguments.get("primitive").and_then(Value::as_str) else {
        return tool_err(
            "schema",
            "invalid_arguments",
            "missing required string field `primitive`",
            Some("primitive"),
        );
    };
    let Some(schema) = schema_value(primitive) else {
        return tool_err(
            primitive,
            "unknown_primitive",
            format!("unknown primitive {primitive:?}"),
            Some("primitive"),
        );
    };
    match serde_json::to_string_pretty(&schema) {
        Ok(text) => tool_ok(primitive, text),
        Err(error) => tool_err(primitive, "serialization_error", error.to_string(), None),
    }
}

fn exec_session(arguments: &Value) -> Value {
    let Some(obj) = arguments.as_object() else {
        return tool_err(
            "session",
            "invalid_arguments",
            "arguments must be an object",
            None,
        );
    };
    let (Some(db), Some(session_id), Some(op)) = (
        obj.get("db").and_then(Value::as_str),
        obj.get("session_id").and_then(Value::as_str),
        obj.get("op"),
    ) else {
        return tool_err(
            "session",
            "invalid_arguments",
            "required fields: db (string), session_id (string), op (object)",
            None,
        );
    };
    let raw = match serde_json::to_string(op) {
        Ok(raw) => raw,
        Err(error) => {
            return tool_err(
                "session",
                "invalid_arguments",
                error.to_string(),
                Some("op"),
            )
        }
    };
    match session_cli::run_session_raw(Path::new(db), session_id, &raw) {
        Ok(text) => tool_ok("session", text),
        Err(error) => cli_error_to_tool("session", error),
    }
}

fn exec_workflow(arguments: &Value) -> Value {
    let workflow = arguments.get("workflow").and_then(Value::as_str);
    if workflow != Some("architecture_smoke") {
        return tool_err(
            "workflow",
            "invalid_arguments",
            "field `workflow` must be \"architecture_smoke\"",
            Some("workflow"),
        );
    }
    match run_architecture_direct_db_access_smoke() {
        Ok(report) => match serde_json::to_string_pretty(&report) {
            Ok(text) => tool_ok("workflow", text),
            Err(error) => tool_err("workflow", "serialization_error", error.to_string(), None),
        },
        Err(error) => tool_err("workflow", "runtime_error", error.to_string(), None),
    }
}

fn exec_primitive(primitive: &str, arguments: &Value) -> Value {
    let Some(obj) = arguments.as_object() else {
        return tool_err(
            primitive,
            "invalid_arguments",
            "arguments must be an object",
            None,
        );
    };
    let Some(input) = obj.get("input") else {
        return tool_err(
            primitive,
            "invalid_arguments",
            "missing required field `input` (object)",
            Some("input"),
        );
    };
    let compact = obj.get("compact").and_then(Value::as_bool).unwrap_or(false);
    let ai_agent = match parse_audience(obj) {
        Ok(flag) => flag,
        Err(msg) => return tool_err(primitive, "invalid_arguments", msg, Some("audience")),
    };
    let max_tokens = match parse_opt_usize(obj, "max_tokens") {
        Ok(v) => v,
        Err(msg) => return tool_err(primitive, "invalid_arguments", msg, Some("max_tokens")),
    };
    let max_items = match parse_opt_usize(obj, "max_items") {
        Ok(v) => v,
        Err(msg) => return tool_err(primitive, "invalid_arguments", msg, Some("max_items")),
    };
    match run_primitive_from_value(primitive, input, compact, ai_agent, max_tokens, max_items) {
        Ok(text) => tool_ok(primitive, text),
        Err(error) => cli_error_to_tool(primitive, error),
    }
}

fn parse_audience(obj: &Map<String, Value>) -> Result<bool, String> {
    match obj.get("audience") {
        None => Ok(false),
        Some(Value::String(s)) if s == "ai_agent" => Ok(true),
        Some(_) => Err("field `audience` must be \"ai_agent\" when supplied".to_owned()),
    }
}

fn parse_opt_usize(obj: &Map<String, Value>, key: &str) -> Result<Option<usize>, String> {
    match obj.get(key) {
        None => Ok(None),
        Some(Value::Number(num)) => match num.as_u64().and_then(|v| usize::try_from(v).ok()) {
            Some(v) if v >= 1 => Ok(Some(v)),
            _ => Err(format!("field `{key}` must be a positive integer")),
        },
        Some(_) => Err(format!("field `{key}` must be a positive integer")),
    }
}

fn tool_ok(primitive: &str, text: String) -> Value {
    if text.len() > MAX_TOOL_OUTPUT_BYTES {
        return tool_err(
            primitive,
            "output_budget_exceeded",
            format!(
                "tool output ({} bytes) exceeds MCP limit ({MAX_TOOL_OUTPUT_BYTES} bytes)",
                text.len()
            ),
            None,
        );
    }
    json!({
        "content": [{ "type": "text", "text": text }],
        "isError": false
    })
}

fn cli_error_to_tool(primitive: &str, error: CliError) -> Value {
    let text = match error {
        CliError::PrimitiveJson(payload) => payload,
        other => error_payload(primitive, "tool_execution_error", other.to_string(), None),
    };
    json!({
        "content": [{ "type": "text", "text": text }],
        "isError": true
    })
}

fn tool_err(
    primitive: &str,
    error_code: &str,
    message: impl Into<String>,
    field_path: Option<&str>,
) -> Value {
    let text = error_payload(primitive, error_code, message, field_path);
    json!({
        "content": [{ "type": "text", "text": text }],
        "isError": true
    })
}

fn error_payload(
    primitive: &str,
    error_code: &str,
    message: impl Into<String>,
    field_path: Option<&str>,
) -> String {
    let hint = if error_code == "output_budget_exceeded" {
        "retry with compact=true or audience=\"ai_agent\" and max_tokens".to_owned()
    } else {
        format!("inspect contract via hg_schema or highergraphen://schemas/{primitive}")
    };
    let mut payload = json!({
        "schema": ERROR_SCHEMA_ID,
        "error_code": error_code,
        "primitive": primitive,
        "message": message.into(),
        "hint": hint,
        "schema_command": format!("highergraphen schema {primitive}")
    });
    if let (Some(path), Some(obj)) = (field_path, payload.as_object_mut()) {
        obj.insert("field_path".to_owned(), Value::String(path.to_owned()));
    }
    payload.to_string()
}
