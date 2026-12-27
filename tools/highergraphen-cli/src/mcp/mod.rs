//! Pure-Rust stdio JSON-RPC 2.0 MCP server exposing all 30 HigherGraphen primitives,
//! schemas, stateful reasoning sessions, and deterministic workflows (#35).
//!
//! Writes strictly newline-delimited JSON-RPC frames to stdout. No diagnostics
//! or non-protocol text are ever emitted to stdout.

mod handlers;
mod tools;

use crate::cli_error::CliError;
use serde::Deserialize;
use serde_json::{json, Value};
use std::io::{self, BufRead, BufReader, BufWriter, Write};

pub(crate) const PROTOCOL_VERSION: &str = "2024-11-05";
const MAX_REQUEST_BYTES: usize = 2 * 1024 * 1024;
const ERR_PARSE: i64 = -32700;
const ERR_INVALID_REQUEST: i64 = -32600;

#[derive(Debug, Deserialize)]
struct JsonRpcRequest {
    jsonrpc: Option<String>,
    #[serde(default)]
    id: Option<Value>,
    method: String,
    #[serde(default)]
    params: Option<Value>,
}

pub(crate) fn run_stdio() -> Result<(), CliError> {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let reader = BufReader::new(stdin.lock());
    let writer = BufWriter::new(stdout.lock());
    serve(reader, writer)
}

pub(crate) fn serve<R: BufRead, W: Write>(mut reader: R, mut writer: W) -> Result<(), CliError> {
    let mut line = String::new();
    loop {
        line.clear();
        let read = reader
            .read_line(&mut line)
            .map_err(CliError::write_output)?;
        if read == 0 {
            break;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(response) = process_line(trimmed) {
            write_frame(&mut writer, &response)?;
        }
    }
    Ok(())
}

fn process_line(trimmed: &str) -> Option<Value> {
    if trimmed.len() > MAX_REQUEST_BYTES {
        return Some(error_response(
            Value::Null,
            ERR_INVALID_REQUEST,
            format!("request exceeds {MAX_REQUEST_BYTES} byte limit"),
        ));
    }
    let request: JsonRpcRequest = match serde_json::from_str(trimmed) {
        Ok(req) => req,
        Err(error) => {
            return Some(error_response(
                Value::Null,
                ERR_PARSE,
                format!("parse error: {error}"),
            ));
        }
    };
    if request.jsonrpc.as_deref() != Some("2.0") {
        let id = request.id.unwrap_or(Value::Null);
        return Some(error_response(
            id,
            ERR_INVALID_REQUEST,
            "jsonrpc must be \"2.0\"",
        ));
    }
    let id = request.id?;
    Some(handlers::handle_request(
        id,
        &request.method,
        request.params,
    ))
}

fn error_response(id: Value, code: i64, message: impl Into<String>) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {
            "code": code,
            "message": message.into(),
        }
    })
}

fn result_response(id: Value, result: Value) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": result,
    })
}

fn write_frame<W: Write>(writer: &mut W, payload: &Value) -> Result<(), CliError> {
    let encoded = serde_json::to_string(payload).map_err(|error| {
        CliError::PrimitiveJson(format!("failed to serialize MCP response: {error}"))
    })?;
    writer
        .write_all(encoded.as_bytes())
        .and_then(|()| writer.write_all(b"\n"))
        .and_then(|()| writer.flush())
        .map_err(CliError::write_output)
}
