//! End-to-end stdio JSON-RPC 2.0 protocol tests for `highergraphen mcp` (#35).

use serde_json::{json, Value};
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    path::PathBuf,
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
    time::{SystemTime, UNIX_EPOCH},
};

struct McpClient {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    next_id: u64,
}

impl McpClient {
    fn spawn() -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_highergraphen"))
            .arg("mcp")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn highergraphen mcp");
        let stdin = child.stdin.take().expect("stdin pipe");
        let stdout = BufReader::new(child.stdout.take().expect("stdout pipe"));
        Self {
            child,
            stdin,
            stdout,
            next_id: 1,
        }
    }

    fn notify(&mut self, method: &str, params: Value) {
        let frame = json!({
            "jsonrpc": "2.0",
            "method": method,
            "params": params
        });
        writeln!(self.stdin, "{}", serde_json::to_string(&frame).unwrap()).unwrap();
        self.stdin.flush().unwrap();
    }

    fn request(&mut self, method: &str, params: Value) -> Value {
        let id = self.next_id;
        self.next_id += 1;
        let frame = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params
        });
        writeln!(self.stdin, "{}", serde_json::to_string(&frame).unwrap()).unwrap();
        self.stdin.flush().unwrap();

        let mut line = String::new();
        let bytes = self.stdout.read_line(&mut line).expect("read mcp response");
        assert!(bytes > 0, "unexpected EOF waiting for response to {method}");
        let resp: Value = serde_json::from_str(line.trim())
            .unwrap_or_else(|e| panic!("non-JSON-RPC line on stdout: {line:?} ({e})"));
        assert_eq!(resp["jsonrpc"], "2.0");
        assert_eq!(resp["id"], id);
        resp
    }

    fn call_tool(&mut self, name: &str, arguments: Value) -> (bool, Value) {
        let resp = self.request(
            "tools/call",
            json!({ "name": name, "arguments": arguments }),
        );
        let result = &resp["result"];
        let is_error = result["isError"].as_bool().expect("isError bool");
        let text = result["content"][0]["text"].as_str().expect("text content");
        let parsed: Value = serde_json::from_str(text).expect("tool text is valid JSON");
        (is_error, parsed)
    }

    fn close(self) -> (i32, String) {
        drop(self.stdin);
        let output = self.child.wait_with_output().expect("wait mcp exit");
        let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
        (output.status.code().unwrap_or(-1), stderr)
    }
}

fn temp_db_path(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    std::env::temp_dir().join(format!(
        "hg-mcp-{label}-{}-{nanos}.sqlite",
        std::process::id()
    ))
}

#[test]
fn mcp_initialize_discovery_and_resources() {
    let mut client = McpClient::spawn();

    let init = client.request("initialize", json!({ "protocolVersion": "2024-11-05" }));
    assert_eq!(init["result"]["protocolVersion"], "2024-11-05");
    assert_eq!(init["result"]["serverInfo"]["name"], "highergraphen");

    // Notification must emit zero response frames before the following ping.
    client.notify("notifications/initialized", json!({}));
    let ping = client.request("ping", json!({}));
    assert_eq!(ping["result"], json!({}));

    let tools = client.request("tools/list", json!({}));
    let tool_list = tools["result"]["tools"].as_array().expect("tools array");
    assert_eq!(tool_list.len(), 34);
    for tool in tool_list {
        assert!(tool["name"].is_string());
        assert!(tool["description"].is_string());
        assert!(tool["inputSchema"].is_object());
    }

    let resources = client.request("resources/list", json!({}));
    let res_list = resources["result"]["resources"]
        .as_array()
        .expect("resources");
    assert_eq!(res_list.len(), 31);

    let cat_res = client.request(
        "resources/read",
        json!({ "uri": "highergraphen://catalog" }),
    );
    let cat_json: Value =
        serde_json::from_str(cat_res["result"]["contents"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(cat_json["primitives"].as_array().unwrap().len(), 30);

    let sat_res = client.request(
        "resources/read",
        json!({ "uri": "highergraphen://schemas/sat" }),
    );
    let sat_schema: Value =
        serde_json::from_str(sat_res["result"]["contents"][0]["text"].as_str().unwrap()).unwrap();
    assert!(sat_schema["example_input"].is_object());

    let (code, stderr) = client.close();
    assert_eq!(code, 0);
    assert!(stderr.is_empty(), "expected empty stderr, got: {stderr}");
}

#[test]
fn mcp_calls_all_categories_session_workflow_and_errors() {
    let mut client = McpClient::spawn();
    let _ = client.request("initialize", json!({ "protocolVersion": "2024-11-05" }));

    let (err, cat) = client.call_tool("hg_catalog", json!({}));
    assert!(!err);
    assert_eq!(cat["primitives"].as_array().unwrap().len(), 30);

    // nl_logic: sat + ai_agent projection
    let (err, sat_schema) = client.call_tool("hg_schema", json!({ "primitive": "sat" }));
    assert!(!err);
    let (err, sat_out) =
        client.call_tool("hg_sat", json!({ "input": sat_schema["example_input"] }));
    assert!(!err);
    assert_eq!(sat_out["status"], "obstructed");
    assert_eq!(sat_out["candidate_review_status"], "unreviewed");

    let (err, ai_proj) = client.call_tool(
        "hg_sat",
        json!({
            "input": sat_schema["example_input"],
            "audience": "ai_agent",
            "max_tokens": 400
        }),
    );
    assert!(!err);
    assert_eq!(ai_proj["schema"], "highergraphen.ai_agent.projection.v1");

    // Representative primitives from the other 4 categories
    for (primitive, compact) in [
        ("dowker", false),
        ("tropical", false),
        ("model_checking", false),
        ("voi", true),
    ] {
        let (err, schema) = client.call_tool("hg_schema", json!({ "primitive": primitive }));
        assert!(!err, "schema failed for {primitive}");
        let (err, out) = client.call_tool(
            &format!("hg_{primitive}"),
            json!({ "input": schema["example_input"], "compact": compact }),
        );
        assert!(!err, "call failed for {primitive}: {out}");
        assert_eq!(out["schema"], "highergraphen.primitive.envelope.v1");
        assert_eq!(out["primitive"], primitive);
    }

    // Built-in workflow
    let (err, wf) = client.call_tool("hg_workflow", json!({ "workflow": "architecture_smoke" }));
    assert!(!err);
    assert_eq!(wf["result"]["status"], "violation_detected");
    assert_eq!(
        wf["result"]["completion_candidates"][0]["review_status"],
        "unreviewed"
    );

    // Stateful SQLite session round-trip
    let db = temp_db_path("session");
    let db_str = db.to_string_lossy().into_owned();
    let (err, created) = client.call_tool(
        "hg_session",
        json!({ "db": db_str, "session_id": "mcp-s1", "op": { "op": "create", "note": "mcp test" } }),
    );
    assert!(!err, "session create failed: {created}");
    let (err, asserted) = client.call_tool(
        "hg_session",
        json!({
            "db": db_str,
            "session_id": "mcp-s1",
            "op": {
                "op": "assert",
                "request": {
                    "id": "n1",
                    "kind": "norm",
                    "payload": {
                        "id": "n1",
                        "scope": "api",
                        "conditions": ["prod"],
                        "modality": "obligation",
                        "target": { "action": "audit_log", "negated": false },
                        "entrenchment": 1,
                        "effective_version": 1
                    }
                }
            }
        }),
    );
    assert!(!err, "session assert failed: {asserted}");
    assert_eq!(asserted["review_status"], "unreviewed");
    let (err, verified) = client.call_tool(
        "hg_session",
        json!({
            "db": db_str,
            "session_id": "mcp-s1",
            "op": { "op": "verify", "request": { "active_conditions": ["prod"] } }
        }),
    );
    assert!(!err, "session verify failed: {verified}");

    // Schema v7 CAS assert (match succeeds, stale expected_seq errors) + history query ops.
    let (err, cas_ok) = client.call_tool(
        "hg_session",
        json!({
            "db": db_str,
            "session_id": "mcp-s1",
            "op": {
                "op": "assert",
                "expected_seq": 2,
                "request": {
                    "id": "c_cas",
                    "kind": "clause",
                    "payload": { "id": "c_cas", "literals": [{ "variable": "k", "negated": false }] }
                }
            }
        }),
    );
    assert!(!err, "CAS assert failed: {cas_ok}");
    assert_eq!(cas_ok["seq"], 3);
    let (is_err, cas_stale) = client.call_tool(
        "hg_session",
        json!({
            "db": db_str,
            "session_id": "mcp-s1",
            "op": {
                "op": "assert",
                "expected_seq": 1,
                "request": {
                    "id": "c_stale",
                    "kind": "clause",
                    "payload": { "id": "c_stale", "literals": [{ "variable": "m", "negated": false }] }
                }
            }
        }),
    );
    assert!(is_err, "stale CAS should return isError=true: {cas_stale}");
    let (err, rh) = client.call_tool(
        "hg_session",
        json!({ "db": db_str, "session_id": "mcp-s1", "op": { "op": "resolution_history", "space_id": "sp:none" } }),
    );
    assert!(!err, "resolution_history failed: {rh}");
    assert_eq!(rh["entries"], json!([]));
    let (err, eh) = client.call_tool(
        "hg_session",
        json!({ "db": db_str, "session_id": "mcp-s1", "op": { "op": "evidence_history", "space_id": "sp:none" } }),
    );
    assert!(!err, "evidence_history failed: {eh}");
    assert_eq!(eh["entries"], json!([]));
    let _ = fs::remove_file(&db);

    // Self-repairable errors never crash the server
    let (is_err, missing) = client.call_tool("hg_sat", json!({}));
    assert!(is_err);
    assert_eq!(missing["schema"], "highergraphen.primitive.error.v1");
    assert_eq!(missing["field_path"], "input");

    let (is_err, bad_input) = client.call_tool("hg_sat", json!({ "input": { "bogus": 1 } }));
    assert!(is_err);
    assert_eq!(bad_input["schema"], "highergraphen.primitive.error.v1");
    assert_eq!(bad_input["field_path"], "bogus");

    // Server remains healthy after errors
    let ping = client.request("ping", json!({}));
    assert_eq!(ping["result"], json!({}));

    let (code, stderr) = client.close();
    assert_eq!(code, 0);
    assert!(stderr.is_empty(), "expected empty stderr, got: {stderr}");
}
