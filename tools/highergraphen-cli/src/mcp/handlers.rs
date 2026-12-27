//! JSON-RPC method handlers for the HigherGraphen stdio MCP server.

use super::{error_response, result_response, tools, PROTOCOL_VERSION};
use crate::primitive::{catalog_value, schema_value, PILOT_PRIMITIVES};
use serde_json::{json, Value};

const ERR_INVALID_PARAMS: i64 = -32602;
const ERR_METHOD_NOT_FOUND: i64 = -32601;
const CATALOG_URI: &str = "highergraphen://catalog";
const SCHEMA_URI_PREFIX: &str = "highergraphen://schemas/";

pub(super) fn handle_request(id: Value, method: &str, params: Option<Value>) -> Value {
    let outcome = match method {
        "initialize" => Ok(handle_initialize()),
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({ "tools": tools::list_tools() })),
        "tools/call" => handle_tools_call(params),
        "resources/list" => Ok(json!({ "resources": list_resources() })),
        "resources/read" => handle_resources_read(params),
        _ => Err((ERR_METHOD_NOT_FOUND, format!("method not found: {method}"))),
    };
    match outcome {
        Ok(result) => result_response(id, result),
        Err((code, message)) => error_response(id, code, message),
    }
}

fn handle_initialize() -> Value {
    json!({
        "protocolVersion": PROTOCOL_VERSION,
        "capabilities": {
            "tools": { "listChanged": false },
            "resources": { "subscribe": false, "listChanged": false }
        },
        "serverInfo": {
            "name": "highergraphen",
            "version": env!("CARGO_PKG_VERSION")
        }
    })
}

fn handle_tools_call(params: Option<Value>) -> Result<Value, (i64, String)> {
    let obj = params
        .as_ref()
        .and_then(Value::as_object)
        .ok_or_else(|| (ERR_INVALID_PARAMS, "params must be an object".to_owned()))?;
    let name = obj.get("name").and_then(Value::as_str).ok_or_else(|| {
        (
            ERR_INVALID_PARAMS,
            "params.name must be a string".to_owned(),
        )
    })?;
    let arguments = obj
        .get("arguments")
        .cloned()
        .unwrap_or_else(|| Value::Object(serde_json::Map::new()));
    tools::call_tool(name, arguments)
}

fn list_resources() -> Vec<Value> {
    let mut resources = Vec::with_capacity(1 + PILOT_PRIMITIVES.len());
    resources.push(json!({
        "uri": CATALOG_URI,
        "name": "HigherGraphen Primitive Catalog",
        "description": "Catalog of all 30 deterministic HigherGraphen mathematical and formal-verification primitives.",
        "mimeType": "application/json"
    }));
    for name in PILOT_PRIMITIVES {
        resources.push(json!({
            "uri": format!("{SCHEMA_URI_PREFIX}{name}"),
            "name": format!("Schema: {name}"),
            "description": format!("Input schema, notes, and runnable example_input for primitive '{name}'."),
            "mimeType": "application/json"
        }));
    }
    resources
}

fn handle_resources_read(params: Option<Value>) -> Result<Value, (i64, String)> {
    let uri = params
        .as_ref()
        .and_then(Value::as_object)
        .and_then(|obj| obj.get("uri"))
        .and_then(Value::as_str)
        .ok_or_else(|| (ERR_INVALID_PARAMS, "params.uri must be a string".to_owned()))?;
    let payload = if uri == CATALOG_URI {
        catalog_value()
    } else if let Some(primitive) = uri.strip_prefix(SCHEMA_URI_PREFIX) {
        schema_value(primitive).ok_or_else(|| {
            (
                ERR_INVALID_PARAMS,
                format!("unknown schema resource {uri:?}; see resources/list"),
            )
        })?
    } else {
        return Err((
            ERR_INVALID_PARAMS,
            format!("unknown resource URI {uri:?}; see resources/list"),
        ));
    };
    let text = serde_json::to_string_pretty(&payload)
        .map_err(|e| (ERR_INVALID_PARAMS, format!("serialization failed: {e}")))?;
    Ok(json!({
        "contents": [{
            "uri": uri,
            "mimeType": "application/json",
            "text": text
        }]
    }))
}
