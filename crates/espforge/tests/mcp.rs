//! `espforge mcp`: the stdio JSON-RPC surface over the L3 engine.
//!
//! Every test spawns the binary, writes newline-delimited requests, closes
//! stdin and reads one JSON-RPC response per line of stdout.

use std::process::Command;
use std::process::Stdio;

use serde_json::Value;
use serde_json::json;

fn session(lines: &[String]) -> (Vec<Value>, i32) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_espforge"))
        .arg("mcp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn espforge mcp");
    {
        use std::io::Write;
        let mut stdin = child.stdin.take().expect("the child has stdin");
        for line in lines {
            writeln!(stdin, "{line}").expect("write a request line");
        }
    }
    let output = child.wait_with_output().expect("wait for espforge mcp");
    assert!(
        output.stderr.is_empty(),
        "mcp wrote to stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    let responses = stdout
        .lines()
        .map(|line| serde_json::from_str(line).expect("each response line is JSON"))
        .collect();
    (responses, output.status.code().unwrap_or(-1))
}

fn call(id: i64, tool: &str, arguments: Value) -> String {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "method": "tools/call",
        "params": {"name": tool, "arguments": arguments},
    })
    .to_string()
}

fn payload(response: &Value) -> Value {
    let text = response["result"]["content"][0]["text"]
        .as_str()
        .expect("the tool result carries text");
    serde_json::from_str(text).expect("the tool text is a JSON envelope")
}

#[test]
fn initialize_and_tools_list() {
    let (responses, code) = session(&[
        json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "protocolVersion": "2025-06-18",
                "capabilities": {},
                "clientInfo": {"name": "test", "version": "1"}
            }
        })
        .to_string(),
        json!({"jsonrpc": "2.0", "method": "notifications/initialized"}).to_string(),
        json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}).to_string(),
        json!({"jsonrpc": "2.0", "id": 3, "method": "ping"}).to_string(),
    ]);
    assert_eq!(code, 0);
    assert_eq!(responses.len(), 3, "the notification gets no response");
    assert_eq!(responses[0]["jsonrpc"], "2.0");
    assert_eq!(responses[0]["id"], 1);
    assert_eq!(responses[0]["result"]["protocolVersion"], "2025-06-18");
    assert_eq!(responses[0]["result"]["serverInfo"]["name"], "espforge");

    let tools = responses[1]["result"]["tools"]
        .as_array()
        .expect("tools array");
    let names: Vec<&str> = tools
        .iter()
        .map(|tool| tool["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        [
            "espforge_examples",
            "espforge_check",
            "espforge_generate",
            "espforge_doctor"
        ]
    );
    for tool in tools {
        assert_eq!(tool["inputSchema"]["type"], "object");
        assert_eq!(tool["inputSchema"]["additionalProperties"], false);
    }
    assert_eq!(responses[2]["result"], json!({}));
}

#[test]
fn check_tool_returns_a_schema_one_envelope() {
    let (responses, _) = session(&[call(
        1,
        "espforge_check",
        json!({"example": "blink", "chip": "esp32s3"}),
    )]);
    assert_eq!(responses[0]["result"]["isError"], false);
    let value = payload(&responses[0]);
    assert_eq!(value["schema"], 1);
    assert_eq!(value["command"], "check");
    assert_eq!(value["ok"], true);
    assert_eq!(value["project"]["chip"], "esp32s3");
    assert!(value["diagnostics"].as_array().unwrap().is_empty());
    assert!(
        value["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|note| note.as_str().unwrap().contains("--chip esp32s3"))
    );
}

#[test]
fn a_failing_check_is_an_error_result_with_diagnostics() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("bad.espf");
    std::fs::write(
        &file,
        "# espforge\n  <project name=\"bad\" />\n  <chip type=\"esp99\" />\n  <runtime type=\"blocking\" />\n# peripherals\n# devices\n# services\n",
    )
    .unwrap();
    let (responses, _) = session(&[call(
        7,
        "espforge_check",
        json!({"file": file.to_str().unwrap()}),
    )]);
    assert_eq!(responses[0]["id"], 7);
    assert_eq!(responses[0]["result"]["isError"], true);
    let value = payload(&responses[0]);
    assert_eq!(value["command"], "check");
    assert_eq!(value["ok"], false);
    assert!(
        !value["diagnostics"].as_array().unwrap().is_empty(),
        "{value}"
    );

    let (responses, _) = session(&[call(8, "espforge_check", json!({"example": "no/such"}))]);
    assert_eq!(responses[0]["result"]["isError"], true);
    let value = payload(&responses[0]);
    assert_eq!(value["command"], "check");
    assert_eq!(value["ok"], false);
    assert!(
        value["error"]
            .as_str()
            .is_some_and(|error| error.contains("no example named")),
        "{value}"
    );
}

#[test]
fn generate_tool_writes_the_project_and_lists_files() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("out");
    let (responses, _) = session(&[call(
        1,
        "espforge_generate",
        json!({"example": "01.Basics/helloworld", "out": out.to_str().unwrap()}),
    )]);
    assert_eq!(responses[0]["result"]["isError"], false);
    let value = payload(&responses[0]);
    assert_eq!(value["schema"], 1);
    assert_eq!(value["command"], "gen");
    assert_eq!(value["ok"], true);
    assert_eq!(value["project"]["name"], "hello_world");
    assert!(out.join("Cargo.toml").is_file());
    let files = value["files"].as_array().unwrap();
    assert!(files.iter().any(|file| file["path"] == "Cargo.toml"));
}

#[test]
fn examples_and_doctor_tools_return_their_envelopes() {
    let (responses, _) = session(&[
        call(1, "espforge_examples", json!({})),
        call(2, "espforge_doctor", json!({})),
    ]);
    let examples = payload(&responses[0]);
    assert_eq!(examples["command"], "examples");
    assert_eq!(examples["ok"], true);
    assert!(!examples["examples"].as_array().unwrap().is_empty());

    let doctor = payload(&responses[1]);
    assert_eq!(doctor["command"], "doctor");
    assert_eq!(doctor["schema"], 1);
    assert!(!doctor["checks"].as_array().unwrap().is_empty());
    assert_eq!(
        responses[1]["result"]["isError"],
        !doctor["ok"].as_bool().unwrap()
    );
}

#[test]
fn protocol_errors_use_json_rpc_codes() {
    let (responses, code) = session(&[
        "not json".to_string(),
        json!({"jsonrpc": "2.0", "id": 3, "method": "nope"}).to_string(),
        call(4, "no_such_tool", json!({})),
        call(5, "espforge_check", json!({"runtime": "nope"})),
        call(6, "espforge_check", json!({"chip": 7})),
        call(7, "espforge_check", json!({"unknown": true})),
    ]);
    assert_eq!(code, 0);
    assert_eq!(responses.len(), 6);
    assert_eq!(responses[0]["id"], Value::Null);
    assert_eq!(responses[0]["error"]["code"], -32700);
    assert_eq!(responses[1]["error"]["code"], -32601);
    assert_eq!(responses[2]["error"]["code"], -32602);
    assert_eq!(responses[3]["error"]["code"], -32602);
    assert_eq!(responses[4]["error"]["code"], -32602);
    assert_eq!(responses[5]["error"]["code"], -32602);
    assert!(
        responses[5]["error"]["message"]
            .as_str()
            .unwrap()
            .contains("unknown")
    );
}

#[test]
fn initialize_falls_back_to_the_latest_protocol() {
    let (responses, _) = session(&[json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": {"protocolVersion": "1999-01-01"}
    })
    .to_string()]);
    assert_eq!(responses[0]["result"]["protocolVersion"], "2025-06-18");
}
