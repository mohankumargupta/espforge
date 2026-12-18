//! `espforge mcp`: an MCP (Model Context Protocol) server on stdin/stdout.
//!
//! A thin L4 adapter over the L3 engine: one JSON-RPC 2.0 object per line in,
//! one per line out, four tools (`espforge_examples`, `espforge_check`,
//! `espforge_generate`, `espforge_doctor`), and the same schema-1 envelopes as
//! `--format json`. No compiler behaviour lives here.

use std::collections::BTreeMap;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::Args;
use espforge_core::answers::{Console, Overrides, Runtime};
use espforge_core::json::Json;
use espforge_core::project::{self, ProjectError};
use espforge_core::source::{Source, resolve_source};
use espforge_core::{doctor_engine, examples};

use crate::json as envelope;

/// The MCP protocol versions this server speaks; the newest is the fallback.
const PROTOCOL_VERSIONS: [&str; 3] = ["2024-11-05", "2025-03-26", "2025-06-18"];
const LATEST_PROTOCOL: &str = "2025-06-18";

const CHECK_KEYS: [&str; 9] = [
    "file",
    "example",
    "chip",
    "runtime",
    "console",
    "name",
    "defaults",
    "options",
    "driver_dirs",
];

const GENERATE_KEYS: [&str; 11] = [
    "file",
    "example",
    "chip",
    "runtime",
    "console",
    "name",
    "defaults",
    "options",
    "driver_dirs",
    "out",
    "runtime_path",
];

#[derive(Args, Debug, Clone, Default)]
pub struct McpArgs {}

pub fn run(_args: McpArgs) -> ExitCode {
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout().lock();
    for line in stdin.lock().lines() {
        let Ok(line) = line else {
            return ExitCode::from(2);
        };
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let Some(response) = handle_line(line) else {
            continue;
        };
        if writeln!(stdout, "{}", response.compact()).is_err() || stdout.flush().is_err() {
            return ExitCode::FAILURE;
        }
    }
    ExitCode::SUCCESS
}

fn handle_line(line: &str) -> Option<Json> {
    let request = match Json::parse(line) {
        Ok(value) => value,
        Err(message) => {
            return Some(error_response(
                Json::Null,
                -32700,
                &format!("Parse error: {message}"),
            ));
        }
    };
    let Some(object) = request.as_object() else {
        return Some(error_response(
            Json::Null,
            -32600,
            "Invalid Request: expected an object",
        ));
    };
    let method = match object.get("method").and_then(Json::as_str) {
        Some(method) => method,
        None => {
            let id = object.get("id").cloned().unwrap_or(Json::Null);
            return Some(error_response(
                id,
                -32600,
                "Invalid Request: missing `method`",
            ));
        }
    };
    // A message without an `id` is a notification and gets no response.
    if !object.contains_key("id") || method.starts_with("notifications/") {
        return None;
    }
    let id = object.get("id").cloned().unwrap_or(Json::Null);
    let params = object.get("params").cloned().unwrap_or(Json::Null);
    match method {
        "initialize" => Some(result_response(id, initialize(&params))),
        "ping" => Some(result_response(id, Json::Object(BTreeMap::new()))),
        "tools/list" => Some(result_response(id, tools_list())),
        "tools/call" => match call_tool(&params) {
            Ok(value) => Some(result_response(id, value)),
            Err((code, message)) => Some(error_response(id, code, &message)),
        },
        other => Some(error_response(
            id,
            -32601,
            &format!("Method not found: {other}"),
        )),
    }
}

fn initialize(params: &Json) -> Json {
    let requested = params.get("protocolVersion").and_then(Json::as_str);
    let version = requested
        .filter(|version| PROTOCOL_VERSIONS.contains(version))
        .unwrap_or(LATEST_PROTOCOL);
    object(vec![
        ("protocolVersion", string(version)),
        ("capabilities", object(vec![("tools", object(vec![]))])),
        (
            "serverInfo",
            object(vec![
                ("name", string("espforge")),
                ("version", string(env!("CARGO_PKG_VERSION"))),
            ]),
        ),
    ])
}

fn tools_list() -> Json {
    let mut properties = override_properties();
    properties.push((
        "file",
        prop(
            "string",
            "Path to the ESPF project file or its directory. Default: the single .espf/.espf.txt in the current directory.",
        ),
    ));
    properties.push((
        "example",
        prop(
            "string",
            "Embedded example instead of a file (category/name, or a short name like blink).",
        ),
    ));
    let check_tool = tool(
        "espforge_check",
        "Validate a project without writing anything. Returns the schema-1 `check` envelope, or a failure envelope with diagnostics.",
        properties.clone(),
    );

    let mut generate_properties = properties;
    generate_properties.push((
        "out",
        prop(
            "string",
            "Output directory for the generated project (default: build).",
        ),
    ));
    generate_properties.push((
        "runtime_path",
        prop(
            "string",
            "Local espforge-runtime crate directory instead of the published one.",
        ),
    ));
    let generate_tool = tool(
        "espforge_generate",
        "Generate a firmware project into an output directory. Returns the schema-1 `gen` envelope with every written file and its SHA-256.",
        generate_properties,
    );

    let examples_tool = tool(
        "espforge_examples",
        "List the embedded example projects. Returns the schema-1 `examples` envelope.",
        vec![],
    );
    let doctor_tool = tool(
        "espforge_doctor",
        "Check environment and toolchain readiness for ESP32 development. Returns the schema-1 `doctor` envelope.",
        vec![],
    );

    object(vec![(
        "tools",
        Json::Array(vec![examples_tool, check_tool, generate_tool, doctor_tool]),
    )])
}

fn override_properties() -> Vec<(&'static str, Json)> {
    vec![
        (
            "chip",
            prop("string", "Chip override, for example esp32c3."),
        ),
        (
            "runtime",
            enum_prop(&["blocking", "embassy"], "Runtime override."),
        ),
        (
            "console",
            enum_prop(&["uart", "jtag-serial"], "Console override."),
        ),
        ("name", prop("string", "Project name override.")),
        (
            "defaults",
            prop("boolean", "Fill unspecified options from their defaults."),
        ),
        (
            "options",
            array_prop("string", "Option overrides as NAME=VALUE."),
        ),
        (
            "driver_dirs",
            array_prop("string", "Extra directories of driver manifests."),
        ),
    ]
}

fn tool(name: &str, description: &str, properties: Vec<(&str, Json)>) -> Json {
    object(vec![
        ("name", string(name)),
        ("description", string(description)),
        ("inputSchema", input_schema(properties)),
    ])
}

fn input_schema(properties: Vec<(&str, Json)>) -> Json {
    object(vec![
        ("type", string("object")),
        ("properties", object(properties)),
        ("additionalProperties", Json::Bool(false)),
    ])
}

fn prop(kind: &str, description: &str) -> Json {
    object(vec![
        ("type", string(kind)),
        ("description", string(description)),
    ])
}

fn array_prop(items: &str, description: &str) -> Json {
    object(vec![
        ("type", string("array")),
        ("items", object(vec![("type", string(items))])),
        ("description", string(description)),
    ])
}

fn enum_prop(values: &[&str], description: &str) -> Json {
    object(vec![
        (
            "type",
            Json::Array(values.iter().map(|value| string(value)).collect()),
        ),
        ("description", string(description)),
    ])
}

fn call_tool(params: &Json) -> Result<Json, (i64, String)> {
    let invalid = |message: String| (-32602, format!("Invalid params: {message}"));
    let params_object = params
        .as_object()
        .ok_or_else(|| invalid("expected an object".to_string()))?;
    let name = params_object
        .get("name")
        .and_then(Json::as_str)
        .ok_or_else(|| invalid("missing `name`".to_string()))?;
    let empty = Json::Object(BTreeMap::new());
    let arguments = params_object
        .get("arguments")
        .filter(|value| !matches!(value, Json::Null))
        .unwrap_or(&empty);
    let (payload, is_error) = match name {
        "espforge_examples" => tool_examples(arguments),
        "espforge_check" => tool_check(arguments),
        "espforge_generate" => tool_generate(arguments),
        "espforge_doctor" => tool_doctor(arguments),
        other => return Err((-32602, format!("Unknown tool: {other}"))),
    }
    .map_err(invalid)?;
    Ok(object(vec![
        (
            "content",
            Json::Array(vec![object(vec![
                ("type", string("text")),
                ("text", Json::String(payload.compact())),
            ])]),
        ),
        ("isError", Json::Bool(is_error)),
    ]))
}

fn tool_examples(args: &Json) -> Result<(Json, bool), String> {
    allow_keys(args, &[])?;
    Ok((envelope::examples(&examples::list()), false))
}

fn tool_doctor(args: &Json) -> Result<(Json, bool), String> {
    allow_keys(args, &[])?;
    let report = doctor_engine::inspect();
    let payload = envelope::doctor(
        report.all_ok,
        report
            .checks
            .iter()
            .map(doctor_engine::check_json)
            .collect(),
        report.chips.iter().map(doctor_engine::chip_json).collect(),
    );
    Ok((payload, !report.all_ok))
}

fn tool_check(args: &Json) -> Result<(Json, bool), String> {
    allow_keys(args, &CHECK_KEYS)?;
    let overrides = bind_overrides(args)?;
    let source = match resolve(args) {
        Ok(source) => source,
        Err(message) => return Ok((envelope::failure("check", &message), true)),
    };
    match project::check(&source, &overrides) {
        Ok(report) => Ok((envelope::check(&report.summary, &report.notes), false)),
        Err(error) => Ok((failure("check", error), true)),
    }
}

fn tool_generate(args: &Json) -> Result<(Json, bool), String> {
    allow_keys(args, &GENERATE_KEYS)?;
    let overrides = bind_overrides(args)?;
    let out = string_arg(args, "out")?.unwrap_or_else(|| "build".to_string());
    let runtime_path = string_arg(args, "runtime_path")?.map(PathBuf::from);
    let source = match resolve(args) {
        Ok(source) => source,
        Err(message) => return Ok((envelope::failure("gen", &message), true)),
    };
    match project::generate_with(&source, Path::new(&out), &overrides, runtime_path) {
        Ok(written) => Ok((
            envelope::generated(&written.summary, &written.notes, &written.files),
            false,
        )),
        Err(error) => Ok((failure("gen", error), true)),
    }
}

fn resolve(args: &Json) -> Result<Source, String> {
    let file = string_arg(args, "file")?;
    let example = string_arg(args, "example")?;
    resolve_source(
        file.as_deref().map(Path::new),
        example.as_deref(),
        Path::new("."),
    )
}

fn bind_overrides(args: &Json) -> Result<Overrides, String> {
    let runtime = match string_arg(args, "runtime")? {
        None => None,
        Some(text) => Some(Runtime::parse(&text).ok_or_else(|| {
            format!("`runtime` must be \"blocking\" or \"embassy\", got \"{text}\"")
        })?),
    };
    let console = match string_arg(args, "console")? {
        None => None,
        Some(text) => Some(Console::parse(&text).ok_or_else(|| {
            format!("`console` must be \"uart\" or \"jtag-serial\", got \"{text}\"")
        })?),
    };
    Ok(Overrides {
        name: string_arg(args, "name")?,
        chip: string_arg(args, "chip")?,
        runtime,
        console,
        defaults: bool_arg(args, "defaults")?,
        options: string_list_arg(args, "options")?,
        driver_dirs: string_list_arg(args, "driver_dirs")?
            .into_iter()
            .map(PathBuf::from)
            .collect(),
    })
}

fn failure(command: &str, error: ProjectError) -> Json {
    match error {
        ProjectError::Diagnostics(items) => envelope::diagnostics_failure(command, &items),
        ProjectError::User(message) => envelope::failure(command, &message),
        ProjectError::Internal(message) => envelope::failure(command, &message),
        ProjectError::Io(message) => envelope::failure(command, &format!("io error: {message}")),
    }
}

fn allow_keys(args: &Json, allowed: &[&str]) -> Result<(), String> {
    let object = args.as_object().ok_or("expected an object")?;
    for key in object.keys() {
        if !allowed.contains(&key.as_str()) {
            return Err(format!("unexpected argument `{key}`"));
        }
    }
    Ok(())
}

fn arg<'a>(args: &'a Json, key: &str) -> Option<&'a Json> {
    args.get(key).filter(|value| !matches!(value, Json::Null))
}

fn string_arg(args: &Json, key: &str) -> Result<Option<String>, String> {
    match arg(args, key) {
        None => Ok(None),
        Some(Json::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err(format!("`{key}` must be a string")),
    }
}

fn bool_arg(args: &Json, key: &str) -> Result<Option<bool>, String> {
    match arg(args, key) {
        None => Ok(None),
        Some(Json::Bool(value)) => Ok(Some(*value)),
        Some(_) => Err(format!("`{key}` must be a boolean")),
    }
}

fn string_list_arg(args: &Json, key: &str) -> Result<Vec<String>, String> {
    match arg(args, key) {
        None => Ok(Vec::new()),
        Some(Json::Array(items)) => items
            .iter()
            .map(|item| match item {
                Json::String(text) => Ok(text.clone()),
                _ => Err(format!("`{key}` must be an array of strings")),
            })
            .collect(),
        Some(_) => Err(format!("`{key}` must be an array of strings")),
    }
}

fn result_response(id: Json, result: Json) -> Json {
    object(vec![
        ("jsonrpc", string("2.0")),
        ("id", id),
        ("result", result),
    ])
}

fn error_response(id: Json, code: i64, message: &str) -> Json {
    object(vec![
        ("jsonrpc", string("2.0")),
        ("id", id),
        (
            "error",
            object(vec![
                ("code", Json::Number(code)),
                ("message", string(message)),
            ]),
        ),
    ])
}

fn object(entries: Vec<(&str, Json)>) -> Json {
    let mut map = BTreeMap::new();
    for (key, value) in entries {
        map.insert(key.to_string(), value);
    }
    Json::Object(map)
}

fn string(text: &str) -> Json {
    Json::String(text.to_string())
}
