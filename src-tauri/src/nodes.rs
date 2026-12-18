//! Built-in node library.
//!
//! Each node is a small, independently testable unit. Most nodes are pure
//! synchronous transforms wrapped in [`SyncNode`]; the delay node has its own
//! async implementation so cancellation is honoured while sleeping.

use crate::context::{Cancellation, Envelope, ExecutionContext, LogLevel, NodeInput, NodeOutput};
use crate::domain::{DataType, Port};
use crate::error::{FlowForgeError, Result};
use crate::plugins::DiscoveredPlugin;
use crate::registry::{NodeCategory, NodeDefinition, NodeExecutor, NodeRegistry};
use crate::scripting::{ScriptLanguage, ScriptPolicy, ScriptRequest, ScriptRuntime};
use async_trait::async_trait;
use serde_json::{json, Value};
use sqlx::sqlite::{SqliteArguments, SqliteConnectOptions, SqlitePoolOptions, SqliteRow};
use sqlx::query::Query;
use sqlx::{Column, Row};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

/// Adapter for synchronous node functions.
struct SyncNode(fn(&ExecutionContext, NodeInput) -> Result<NodeOutput>);

#[async_trait]
impl NodeExecutor for SyncNode {
    async fn execute(&self, ctx: &ExecutionContext, input: NodeInput) -> Result<NodeOutput> {
        (self.0)(ctx, input)
    }
}

/// Async delay node that honours cancellation.
struct DelayNode;
#[async_trait]
impl NodeExecutor for DelayNode {
    async fn execute(&self, ctx: &ExecutionContext, input: NodeInput) -> Result<NodeOutput> {
        let ms = input
            .config
            .get("ms")
            .and_then(|v| v.as_u64())
            .unwrap_or(100);
        let ms = ms.min(60_000);
        let sleep = tokio::time::sleep(std::time::Duration::from_millis(ms));
        tokio::select! {
            _ = ctx.cancellation.cancelled() => Err(FlowForgeError::Cancelled),
            _ = sleep => {
                let value = input.port("input").map(|e| e.data.clone()).unwrap_or(Value::Null);
                Ok(NodeOutput::new().with("output", Envelope::json(value)))
            }
        }
    }
}

/// Executes user code in a separate process through the script runtime.
struct ScriptNode {
    language: ScriptLanguage,
}

#[async_trait]
impl NodeExecutor for ScriptNode {
    async fn execute(&self, ctx: &ExecutionContext, input: NodeInput) -> Result<NodeOutput> {
        let source = input
            .config
            .get("source")
            .and_then(|value| value.as_str())
            .unwrap_or_default()
            .to_string();
        if source.trim().is_empty() {
            return Err(FlowForgeError::NodeFailed {
                node: input.node_id.clone(),
                message: "script source is empty".into(),
            });
        }
        let mut request = ScriptRequest::new(self.language, source, input_json(&input, "input"));
        if let Some(timeout) = input.config.get("timeout_ms").and_then(|value| value.as_u64()) {
            request.limits.timeout_ms = timeout.clamp(100, 120_000);
        }
        if let Some(bytes) = input.config.get("max_output_bytes").and_then(|value| value.as_u64()) {
            request.limits.max_output_bytes = bytes as usize;
        }
        request.policy = ScriptPolicy {
            allow_file_access: input
                .config
                .get("allow_file_access")
                .and_then(|value| value.as_bool())
                .unwrap_or(false),
            allow_network: input
                .config
                .get("allow_network")
                .and_then(|value| value.as_bool())
                .unwrap_or(false),
        };
        let outcome = ScriptRuntime::new().run(request).await.map_err(|error| {
            FlowForgeError::NodeFailed {
                node: input.node_id.clone(),
                message: error.to_string(),
            }
        })?;
        ctx.set_variable("last_script_duration_ms", json!(outcome.duration_ms));
        Ok(NodeOutput::new().with("output", Envelope::json(outcome.output)))
    }
}

/// Executes a plugin-declared node by running its JavaScript handler in the
/// script subprocess.
struct PluginNodeExecutor {
    handler: std::path::PathBuf,
}

#[async_trait]
impl NodeExecutor for PluginNodeExecutor {
    async fn execute(&self, _ctx: &ExecutionContext, input: NodeInput) -> Result<NodeOutput> {
        let source = std::fs::read_to_string(&self.handler).map_err(|error| {
            FlowForgeError::NodeFailed {
                node: input.node_id.clone(),
                message: format!("cannot read plugin handler '{}': {error}", self.handler.display()),
            }
        })?;
        let request = ScriptRequest::new(ScriptLanguage::JavaScript, source, input_json(&input, "input"));
        let outcome = ScriptRuntime::new().run(request).await.map_err(|error| {
            FlowForgeError::NodeFailed {
                node: input.node_id.clone(),
                message: error.to_string(),
            }
        })?;
        Ok(NodeOutput::new().with("output", Envelope::json(outcome.output)))
    }
}

/// Register the nodes contributed by enabled plugins.
pub fn register_plugin_nodes(registry: &mut NodeRegistry, plugins: &[DiscoveredPlugin]) {
    for plugin in plugins {
        for node in &plugin.manifest.nodes {
            let Some(handler) = &node.handler else {
                continue;
            };
            let handler_path = plugin.directory.join(handler.as_str());
            if !handler_path.starts_with(plugin.directory.as_path()) {
                // Guard against path traversal in a manifest.
                continue;
            }
            let description = if node.description.is_empty() {
                plugin.manifest.description.clone()
            } else {
                node.description.clone()
            };
            let definition = NodeDefinition {
                type_id: node.type_id.clone(),
                name: node.name.clone(),
                description,
                category: NodeCategory::Plugin,
                version: plugin.manifest.api_version,
                inputs: vec![Port::input("input", "Input", DataType::Any)],
                outputs: vec![Port::output("output", "Output", DataType::Any)],
                config_schema: json!({ "type": "object", "required": [] }),
                example: json!({}),
            };
            registry.register(
                definition,
                Arc::new(PluginNodeExecutor {
                    handler: handler_path,
                }),
            );
        }
    }
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn config_str(input: &NodeInput, key: &str) -> Result<String> {
    match input.config.get(key) {
        Some(Value::String(s)) => Ok(s.clone()),
        Some(other) => Ok(other.to_string()),
        None => Err(FlowForgeError::NodeFailed {
            node: input.node_id.clone(),
            message: format!("missing config '{key}'"),
        }),
    }
}

fn config_str_opt(input: &NodeInput, key: &str) -> Option<String> {
    input
        .config
        .get(key)
        .and_then(|v| v.as_str())
        .map(str::to_string)
}

fn input_json(input: &NodeInput, port: &str) -> Value {
    input
        .port(port)
        .map(|e| e.data.clone())
        .unwrap_or(Value::Null)
}

fn definition(
    type_id: &str,
    name: &str,
    category: NodeCategory,
    description: &str,
    inputs: Vec<Port>,
    outputs: Vec<Port>,
    required_config: &[&str],
    example: Value,
) -> NodeDefinition {
    NodeDefinition {
        type_id: type_id.into(),
        name: name.into(),
        description: description.into(),
        category,
        version: 1,
        inputs,
        outputs,
        config_schema: json!({ "type": "object", "required": required_config }),
        example,
    }
}

// ---------------------------------------------------------------------------
// Trigger nodes
// ---------------------------------------------------------------------------

fn manual_trigger(_ctx: &ExecutionContext, input: NodeInput) -> Result<NodeOutput> {
    let payload = input
        .config
        .get("payload")
        .cloned()
        .unwrap_or_else(|| json!({}));
    Ok(NodeOutput::new().with("output", Envelope::json(payload)))
}

// ---------------------------------------------------------------------------
// Data nodes
// ---------------------------------------------------------------------------

fn set_variable(ctx: &ExecutionContext, input: NodeInput) -> Result<NodeOutput> {
    let name = config_str(&input, "name")?;
    let value = input
        .config
        .get("value")
        .cloned()
        .unwrap_or_else(|| input_json(&input, "input"));
    ctx.set_variable(name.clone(), value.clone());
    let mut out = Envelope::json(value);
    out.metadata.content_type = format!("application/vnd.flowforge.variable+{name}");
    Ok(NodeOutput::new().with("output", out))
}

fn json_parse(_ctx: &ExecutionContext, input: NodeInput) -> Result<NodeOutput> {
    let raw = input_json(&input, "input");
    let value = match raw {
        Value::String(text) => serde_json::from_str(&text)?,
        other => other,
    };
    Ok(NodeOutput::new().with("output", Envelope::json(value)))
}

fn json_get(_ctx: &ExecutionContext, input: NodeInput) -> Result<NodeOutput> {
    let path = config_str(&input, "path")?;
    let mut current = input_json(&input, "input");
    for segment in path.split('.').filter(|s| !s.is_empty()) {
        current = match current {
            Value::Object(map) => map.get(segment).cloned().unwrap_or(Value::Null),
            Value::Array(items) => segment
                .parse::<usize>()
                .ok()
                .and_then(|idx| items.get(idx).cloned())
                .unwrap_or(Value::Null),
            _ => Value::Null,
        };
    }
    Ok(NodeOutput::new().with("output", Envelope::json(current)))
}

fn merge(_ctx: &ExecutionContext, input: NodeInput) -> Result<NodeOutput> {
    let a = input_json(&input, "a");
    let b = input_json(&input, "b");
    let merged = match config_str_opt(&input, "mode").as_deref() {
        Some("object") => {
            let mut map = serde_json::Map::new();
            if let Value::Object(m) = a {
                map.extend(m);
            }
            if let Value::Object(m) = b {
                map.extend(m);
            }
            Value::Object(map)
        }
        _ => json!([a, b]),
    };
    Ok(NodeOutput::new().with("output", Envelope::json(merged)))
}

fn filter(_ctx: &ExecutionContext, input: NodeInput) -> Result<NodeOutput> {
    let field = config_str_opt(&input, "field");
    let expected = input.config.get("equals").cloned().unwrap_or(Value::Null);
    let data = input_json(&input, "input");
    let actual = match &field {
        Some(field) => data.get(field.as_str()).cloned().unwrap_or(Value::Null),
        None => data.clone(),
    };
    if actual == expected {
        Ok(NodeOutput::new().with("output", Envelope::json(data)))
    } else {
        Ok(NodeOutput::new().with("rejected", Envelope::json(data)))
    }
}

// ---------------------------------------------------------------------------
// Logic nodes
// ---------------------------------------------------------------------------

fn compare(actual: &Value, operator: &str, expected: &Value) -> bool {
    match operator {
        "eq" => actual == expected,
        "ne" => actual != expected,
        "gt" => num(actual) > num(expected),
        "gte" => num(actual) >= num(expected),
        "lt" => num(actual) < num(expected),
        "lte" => num(actual) <= num(expected),
        "contains" => match actual {
            Value::String(s) => s.contains(expected.as_str().unwrap_or_default()),
            Value::Array(items) => items.contains(expected),
            _ => false,
        },
        "exists" => !actual.is_null(),
        _ => false,
    }
}

fn num(value: &Value) -> f64 {
    value.as_f64().unwrap_or(f64::NAN)
}

fn if_node(_ctx: &ExecutionContext, input: NodeInput) -> Result<NodeOutput> {
    let operator = config_str_opt(&input, "operator").unwrap_or_else(|| "eq".into());
    let expected = input.config.get("value").cloned().unwrap_or(Value::Null);
    let data = input_json(&input, "input");
    let actual = match config_str_opt(&input, "field") {
        Some(field) => data.get(field.as_str()).cloned().unwrap_or(Value::Null),
        None => data.clone(),
    };
    let port = if compare(&actual, &operator, &expected) {
        "true"
    } else {
        "false"
    };
    Ok(NodeOutput::new().with(port, Envelope::json(data)))
}

fn switch(_ctx: &ExecutionContext, input: NodeInput) -> Result<NodeOutput> {
    let data = input_json(&input, "input");
    let key = config_str_opt(&input, "field");
    let actual = match &key {
        Some(field) => data.get(field.as_str()).cloned().unwrap_or(Value::Null),
        None => data.clone(),
    };
    let cases = input
        .config
        .get("cases")
        .and_then(|c| c.as_array())
        .cloned()
        .unwrap_or_default();
    for case in &cases {
        let expected = case.get("equals").cloned().unwrap_or(Value::Null);
        if actual == expected {
            return Ok(NodeOutput::new().with("match", Envelope::json(case.clone())));
        }
    }
    Ok(NodeOutput::new().with("default", Envelope::json(data)))
}

// ---------------------------------------------------------------------------
// File nodes (workspace sandboxed)
// ---------------------------------------------------------------------------

fn read_file(ctx: &ExecutionContext, input: NodeInput) -> Result<NodeOutput> {
    let path = ctx.resolve_path(&config_str(&input, "path")?)?;
    let content = std::fs::read_to_string(&path)?;
    Ok(NodeOutput::new().with("output", Envelope::text(content)))
}

fn write_file(ctx: &ExecutionContext, input: NodeInput) -> Result<NodeOutput> {
    let path = ctx.resolve_path(&config_str(&input, "path")?)?;
    let content = input
        .config
        .get("content")
        .map(value_to_text)
        .unwrap_or_else(|| value_to_text(&input_json(&input, "input")));
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&path, content.as_bytes())?;
    Ok(NodeOutput::new().with(
        "output",
        Envelope::json(json!({ "path": path.to_string_lossy(), "bytes": content.len() })),
    ))
}

fn value_to_text(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

fn list_directory(ctx: &ExecutionContext, input: NodeInput) -> Result<NodeOutput> {
    let path = ctx.resolve_path(&config_str(&input, "path")?)?;
    let mut entries = Vec::new();
    for entry in std::fs::read_dir(&path)? {
        let entry = entry?;
        let meta = entry.metadata()?;
        entries.push(json!({
            "name": entry.file_name().to_string_lossy(),
            "path": entry.path().to_string_lossy(),
            "is_dir": meta.is_dir(),
            "size": meta.len(),
        }));
    }
    entries.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
    Ok(NodeOutput::new().with("output", Envelope::json(Value::Array(entries))))
}

fn copy_move_file(ctx: &ExecutionContext, input: NodeInput) -> Result<NodeOutput> {
    let from = ctx.resolve_path(&config_str(&input, "from")?)?;
    let to = ctx.resolve_path(&config_str(&input, "to")?)?;
    if let Some(parent) = to.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let operation = config_str_opt(&input, "operation").unwrap_or_else(|| "copy".into());
    match operation.as_str() {
        "move" => std::fs::rename(&from, &to)?,
        _ => {
            std::fs::copy(&from, &to)?;
        }
    }
    Ok(NodeOutput::new().with(
        "output",
        Envelope::json(json!({ "from": from.to_string_lossy(), "to": to.to_string_lossy(), "operation": operation })),
    ))
}

// ---------------------------------------------------------------------------
// Utility nodes
// ---------------------------------------------------------------------------

fn uuid_node(_ctx: &ExecutionContext, _input: NodeInput) -> Result<NodeOutput> {
    let id = uuid::Uuid::new_v4();
    Ok(NodeOutput::new().with(
        "output",
        Envelope::json(json!({ "uuid": id.to_string(), "version": 4 })),
    ))
}

fn date_time(_ctx: &ExecutionContext, _input: NodeInput) -> Result<NodeOutput> {
    let now = chrono::Utc::now();
    Ok(NodeOutput::new().with(
        "output",
        Envelope::json(json!({
            "rfc3339": now.to_rfc3339(),
            "unix": now.timestamp(),
            "date": now.format("%Y-%m-%d").to_string(),
            "time": now.format("%H:%M:%S").to_string(),
        })),
    ))
}

fn string_ops(_ctx: &ExecutionContext, input: NodeInput) -> Result<NodeOutput> {
    let operation = config_str_opt(&input, "operation").unwrap_or_else(|| "uppercase".into());
    let raw = input
        .port("input")
        .map(|e| e.data.clone())
        .unwrap_or(Value::Null);
    let text = value_to_text(&raw);
    let result = match operation.as_str() {
        "lowercase" => text.to_lowercase(),
        "trim" => text.trim().to_string(),
        "replace" => {
            let from = config_str_opt(&input, "from").unwrap_or_default();
            let to = config_str_opt(&input, "to").unwrap_or_default();
            text.replace(from.as_str(), to.as_str())
        }
        "split" => {
            let sep = config_str_opt(&input, "separator").unwrap_or_else(|| ",".into());
            return Ok(NodeOutput::new().with(
                "output",
                Envelope::json(json!(text
                    .split(sep.as_str())
                    .map(str::to_string)
                    .collect::<Vec<_>>())),
            ));
        }
        "length" => {
            return Ok(
                NodeOutput::new().with("output", Envelope::json(json!(text.chars().count())))
            );
        }
        _ => text.to_uppercase(),
    };
    Ok(NodeOutput::new().with("output", Envelope::text(result)))
}

fn number_ops(_ctx: &ExecutionContext, input: NodeInput) -> Result<NodeOutput> {
    let operation = config_str_opt(&input, "operation").unwrap_or_else(|| "add".into());
    let a = input
        .config
        .get("a")
        .and_then(|v| v.as_f64())
        .or_else(|| input.port("a").and_then(|e| e.data.as_f64()))
        .unwrap_or(0.0);
    let b = input
        .config
        .get("b")
        .and_then(|v| v.as_f64())
        .or_else(|| input.port("b").and_then(|e| e.data.as_f64()))
        .unwrap_or(0.0);
    let result = match operation.as_str() {
        "subtract" => a - b,
        "multiply" => a * b,
        "divide" => {
            if b == 0.0 {
                return Err(FlowForgeError::NodeFailed {
                    node: input.node_id.clone(),
                    message: "division by zero".into(),
                });
            }
            a / b
        }
        "min" => a.min(b),
        "max" => a.max(b),
        _ => a + b,
    };
    Ok(NodeOutput::new().with("output", Envelope::json(json!(result))))
}

fn plugin_example(_ctx: &ExecutionContext, input: NodeInput) -> Result<NodeOutput> {
    let message = config_str_opt(&input, "message").unwrap_or_else(|| "hello from a plugin".into());
    Ok(NodeOutput::new().with(
        "output",
        Envelope::json(json!({
            "plugin": "example-tools",
            "message": message,
            "input": input_json(&input, "input"),
        })),
    ))
}

// ---------------------------------------------------------------------------
// HTTP node
// ---------------------------------------------------------------------------

struct HttpRequestNode;

#[derive(Debug, Clone)]
struct ParsedUrl {
    scheme: String,
    host: String,
    port: u16,
    path: String,
}

impl ParsedUrl {
    fn parse(raw: &str) -> Result<Self> {
        let (scheme, rest) = raw
            .split_once("://")
            .ok_or_else(|| FlowForgeError::Validation(format!("invalid URL '{raw}'")))?;
        let scheme = scheme.to_lowercase();
        if scheme != "http" && scheme != "https" {
            return Err(FlowForgeError::Validation(format!(
                "URL scheme '{scheme}' is not allowed (only http and https)"
            )));
        }
        let (authority, path) = match rest.find(|c| c == '/' || c == '?' || c == '#') {
            Some(index) => (&rest[..index], &rest[index..]),
            None => (rest, "/"),
        };
        let authority = authority.rsplit('@').next().unwrap_or(authority);
        let (host, port) = match authority.rsplit_once(':') {
            Some((host, port)) if !port.is_empty() => (
                host.to_string(),
                port.parse::<u16>().map_err(|_| {
                    FlowForgeError::Validation(format!("invalid port in URL '{raw}'"))
                })?,
            ),
            _ => (
                authority.to_string(),
                if scheme == "https" { 443 } else { 80 },
            ),
        };
        if host.is_empty() {
            return Err(FlowForgeError::Validation(format!("URL '{raw}' has no host")));
        }
        Ok(Self {
            scheme,
            host,
            port,
            path: if path.is_empty() { "/".into() } else { path.into() },
        })
    }

    fn host_header(&self) -> String {
        let default_port = if self.scheme == "https" { 443 } else { 80 };
        if self.port == default_port {
            self.host.clone()
        } else {
            format!("{}:{}", self.host, self.port)
        }
    }

    /// URL with sensitive query values masked, safe for logs.
    fn display_masked(&self) -> String {
        format!("{}://{}{}", self.scheme, self.host_header(), mask_query(&self.path))
    }
}

fn is_sensitive_key(key: &str) -> bool {
    let key = key.to_lowercase();
    ["token", "key", "secret", "password", "auth"]
        .iter()
        .any(|needle| key.contains(needle))
}

fn mask_query(path: &str) -> String {
    let Some((base, query)) = path.split_once('?') else {
        return path.to_string();
    };
    let masked: Vec<String> = query
        .split('&')
        .map(|pair| match pair.split_once('=') {
            Some((key, _)) if is_sensitive_key(key) => format!("{key}=***"),
            Some((key, value)) => format!("{key}={value}"),
            None => pair.to_string(),
        })
        .collect();
    format!("{base}?{}", masked.join("&"))
}

fn is_sensitive_header(name: &str) -> bool {
    let name = name.to_lowercase();
    ["authorization", "cookie", "set-cookie", "proxy-authorization", "x-api-key", "api-key", "x-auth-token"]
        .contains(&name.as_str())
        || name.contains("token")
        || name.contains("secret")
}

fn parse_headers(config: &Value) -> Vec<(String, String)> {
    config
        .get("headers")
        .and_then(|value| value.as_object())
        .map(|map| {
            map.iter()
                .filter_map(|(key, value)| {
                    value.as_str().map(|text| (key.clone(), text.to_string()))
                })
                .collect()
        })
        .unwrap_or_default()
}

fn mask_headers(headers: &[(String, String)]) -> Vec<(String, String)> {
    headers
        .iter()
        .map(|(key, value)| {
            if is_sensitive_header(key) {
                (key.clone(), "***".to_string())
            } else {
                (key.clone(), value.clone())
            }
        })
        .collect()
}

fn build_http_request(
    method: &str,
    url: &ParsedUrl,
    headers: &[(String, String)],
    body: Option<&str>,
) -> Vec<u8> {
    let mut request = format!(
        "{method} {} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\n",
        url.path,
        url.host_header()
    );
    for (key, value) in headers {
        request.push_str(&format!("{key}: {value}\r\n"));
    }
    if let Some(body) = body {
        request.push_str(&format!("Content-Length: {}\r\n", body.len()));
    }
    request.push_str("\r\n");
    if let Some(body) = body {
        request.push_str(body);
    }
    request.into_bytes()
}

struct HttpResponse {
    status: u16,
    headers: Vec<(String, String)>,
    body: Value,
}

async fn send_http(url: &ParsedUrl, request: &[u8], max_bytes: usize) -> Result<HttpResponse> {
    if url.scheme == "https" {
        return Err(FlowForgeError::Other(
            "HTTPS is not available in this build: TLS support is not enabled; use an http:// endpoint"
                .into(),
        ));
    }
    let mut stream = TcpStream::connect((url.host.as_str(), url.port))
        .await
        .map_err(|error| {
            FlowForgeError::Other(format!("cannot connect to {}: {error}", url.host_header()))
        })?;
    stream.write_all(request).await?;
    stream.flush().await?;
    let mut raw = Vec::new();
    let mut chunk = [0u8; 8192];
    loop {
        let read = stream.read(&mut chunk).await?;
        if read == 0 {
            break;
        }
        raw.extend_from_slice(&chunk[..read]);
        if raw.len() >= max_bytes {
            raw.truncate(max_bytes);
            break;
        }
    }
    parse_http_response(&raw)
}

fn find_header_end(raw: &[u8]) -> Option<usize> {
    raw.windows(4).position(|window| window == b"\r\n\r\n")
}

fn parse_http_response(raw: &[u8]) -> Result<HttpResponse> {
    let end = find_header_end(raw)
        .ok_or_else(|| FlowForgeError::Other("malformed HTTP response: missing headers".into()))?;
    let head = String::from_utf8_lossy(&raw[..end]);
    let mut lines = head.lines();
    let status_line = lines.next().unwrap_or_default();
    let status = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|code| code.parse().ok())
        .unwrap_or(0);
    let headers = lines
        .filter_map(|line| {
            line.split_once(':')
                .map(|(key, value)| (key.trim().to_lowercase(), value.trim().to_string()))
        })
        .collect();
    let text = String::from_utf8_lossy(&raw[end + 4..]).to_string();
    let body = serde_json::from_str(&text).unwrap_or(Value::String(text));
    Ok(HttpResponse { status, headers, body })
}

#[async_trait]
impl NodeExecutor for HttpRequestNode {
    async fn execute(&self, ctx: &ExecutionContext, input: NodeInput) -> Result<NodeOutput> {
        let url = ParsedUrl::parse(&config_str(&input, "url")?)?;
        let method = config_str_opt(&input, "method")
            .unwrap_or_else(|| "GET".into())
            .to_uppercase();
        if !["GET", "POST", "PUT", "PATCH", "DELETE", "HEAD"].contains(&method.as_str()) {
            return Err(FlowForgeError::Validation(format!(
                "HTTP method '{method}' is not allowed"
            )));
        }
        let timeout_ms = input
            .config
            .get("timeout_ms")
            .and_then(|value| value.as_u64())
            .unwrap_or(10_000)
            .clamp(100, 60_000);
        let max_bytes = input
            .config
            .get("max_response_bytes")
            .and_then(|value| value.as_u64())
            .unwrap_or(1_048_576) as usize;
        let headers = parse_headers(&input.config);
        let body = input
            .config
            .get("body")
            .map(value_to_text)
            .or_else(|| input.port("body").map(|envelope| value_to_text(&envelope.data)));

        // Observability: sensitive headers and query values are masked.
        ctx.log(
            Some(&input.node_id),
            LogLevel::Info,
            format!(
                "HTTP {method} {} headers={}",
                url.display_masked(),
                serde_json::to_string(&mask_headers(&headers)).unwrap_or_else(|_| "[]".into())
            ),
        );

        let request = build_http_request(&method, &url, &headers, body.as_deref());
        let response = tokio::time::timeout(
            Duration::from_millis(timeout_ms),
            send_http(&url, &request, max_bytes),
        )
        .await
        .map_err(|_| FlowForgeError::Timeout {
            node: input.node_id.clone(),
            timeout_ms,
        })??;

        ctx.log(
            Some(&input.node_id),
            LogLevel::Info,
            format!("HTTP response {} ({} headers)", response.status, response.headers.len()),
        );
        Ok(NodeOutput::new()
            .with("body", Envelope::json(response.body))
            .with("status", Envelope::json(json!(response.status))))
    }
}

// ---------------------------------------------------------------------------
// Loop node (explicit, bounded)
// ---------------------------------------------------------------------------

fn loop_node(_ctx: &ExecutionContext, input: NodeInput) -> Result<NodeOutput> {
    let max_iterations = input
        .config
        .get("max_iterations")
        .and_then(|value| value.as_u64())
        .unwrap_or(100)
        .clamp(1, 1_000) as usize;
    let items = match input
        .port("items")
        .map(|envelope| envelope.data.clone())
        .unwrap_or(Value::Null)
    {
        Value::Array(items) => items,
        Value::Null => input
            .config
            .get("items")
            .and_then(|value| value.as_array())
            .cloned()
            .unwrap_or_default(),
        other => vec![other],
    };
    if items.len() > max_iterations {
        return Err(FlowForgeError::NodeFailed {
            node: input.node_id.clone(),
            message: format!(
                "loop requires {} iterations but max_iterations is {}",
                items.len(),
                max_iterations
            ),
        });
    }
    let operation = config_str_opt(&input, "operation").unwrap_or_else(|| "collect".into());
    let mut collected = Vec::new();
    let mut accumulator = 0.0f64;
    for (index, item) in items.iter().enumerate() {
        match operation.as_str() {
            "sum" => accumulator += item.as_f64().unwrap_or(0.0),
            "count" => accumulator += 1.0,
            "join" => collected.push(Value::String(value_to_text(item))),
            "index" => collected.push(json!({ "index": index, "item": item })),
            _ => collected.push(item.clone()),
        }
    }
    let output = match operation.as_str() {
        "sum" | "count" => json!(accumulator),
        _ => Value::Array(collected),
    };
    Ok(NodeOutput::new()
        .with("output", Envelope::json(output))
        .with("count", Envelope::json(json!(items.len()))))
}

// ---------------------------------------------------------------------------
// SQLite query node (workspace-sandboxed, read-only, parameterised)
// ---------------------------------------------------------------------------

struct SqliteQueryNode;

fn bind_param<'q>(
    query: Query<'q, sqlx::Sqlite, SqliteArguments<'q>>,
    value: &Value,
) -> Query<'q, sqlx::Sqlite, SqliteArguments<'q>> {
    match value {
        Value::Null => query.bind(Option::<String>::None),
        Value::Bool(flag) => query.bind(*flag),
        Value::Number(number) => match number.as_i64() {
            Some(integer) => query.bind(integer),
            None => query.bind(number.as_f64().unwrap_or_default()),
        },
        Value::String(text) => query.bind(text.clone()),
        other => query.bind(other.to_string()),
    }
}

fn sqlite_row_to_json(row: &SqliteRow) -> Value {
    let mut map = serde_json::Map::new();
    for (index, column) in row.columns().iter().enumerate() {
        let value = if let Ok(integer) = row.try_get::<i64, _>(index) {
            json!(integer)
        } else if let Ok(float) = row.try_get::<f64, _>(index) {
            json!(float)
        } else if let Ok(text) = row.try_get::<String, _>(index) {
            json!(text)
        } else if let Ok(flag) = row.try_get::<bool, _>(index) {
            json!(flag)
        } else if let Ok(bytes) = row.try_get::<Vec<u8>, _>(index) {
            json!(bytes)
        } else {
            Value::Null
        };
        map.insert(column.name().to_string(), value);
    }
    Value::Object(map)
}

#[async_trait]
impl NodeExecutor for SqliteQueryNode {
    async fn execute(&self, ctx: &ExecutionContext, input: NodeInput) -> Result<NodeOutput> {
        let path = ctx.resolve_path(&config_str(&input, "path")?)?;
        if !path.is_file() {
            return Err(FlowForgeError::NodeFailed {
                node: input.node_id.clone(),
                message: format!("database '{}' does not exist in the workspace", path.display()),
            });
        }
        let sql = config_str(&input, "sql")?;
        let params = input
            .config
            .get("params")
            .and_then(|value| value.as_array())
            .cloned()
            .unwrap_or_default();
        let options = SqliteConnectOptions::new()
            .filename(&path)
            .read_only(true)
            .create_if_missing(false);
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(options)
            .await
            .map_err(|error| FlowForgeError::Database(error.to_string()))?;
        let mut query = sqlx::query(&sql);
        for param in &params {
            query = bind_param(query, param);
        }
        let rows = query.fetch_all(&pool).await.map_err(|error| {
            FlowForgeError::NodeFailed {
                node: input.node_id.clone(),
                message: format!("query failed: {error}"),
            }
        })?;
        pool.close().await;
        let json_rows: Vec<Value> = rows.iter().map(sqlite_row_to_json).collect();
        let count = json_rows.len();
        Ok(NodeOutput::new()
            .with("rows", Envelope::json(Value::Array(json_rows)))
            .with("row_count", Envelope::json(json!(count))))
    }
}

// ---------------------------------------------------------------------------
// Registration
// ---------------------------------------------------------------------------

/// Register every built-in node type.
pub fn register_builtins(registry: &mut NodeRegistry) {
    use NodeCategory::*;

    // Trigger
    registry.register(
        definition(
            "trigger.manual",
            "Manual Trigger",
            Trigger,
            "Starts a workflow with an optional payload.",
            vec![],
            vec![Port::output("output", "Payload", DataType::Any)],
            &[],
            json!({ "payload": { "hello": "world" } }),
        ),
        Arc::new(SyncNode(manual_trigger)),
    );

    // Data
    registry.register(
        definition(
            "data.set_variable",
            "Set Variable",
            Data,
            "Stores a value in the execution variable scope.",
            vec![Port::input("input", "Value", DataType::Any)],
            vec![Port::output("output", "Value", DataType::Any)],
            &["name"],
            json!({ "name": "greeting", "value": "hello" }),
        ),
        Arc::new(SyncNode(set_variable)),
    );
    registry.register(
        definition(
            "data.json_parse",
            "JSON Parse",
            Data,
            "Parses a JSON string into structured data (passes objects through).",
            vec![Port::input("input", "Input", DataType::Any)],
            vec![Port::output("output", "Parsed", DataType::Json)],
            &[],
            json!({}),
        ),
        Arc::new(SyncNode(json_parse)),
    );
    registry.register(
        definition(
            "data.json_get",
            "JSON Get",
            Data,
            "Reads a nested value using a dot path, e.g. `user.address.city`.",
            vec![Port::input("input", "Input", DataType::Json)],
            vec![Port::output("output", "Value", DataType::Any)],
            &["path"],
            json!({ "path": "user.name" }),
        ),
        Arc::new(SyncNode(json_get)),
    );
    registry.register(
        definition(
            "data.merge",
            "Merge",
            Data,
            "Merges two inputs into an array or object.",
            vec![
                Port::input("a", "A", DataType::Any),
                Port::input("b", "B", DataType::Any),
            ],
            vec![Port::output("output", "Merged", DataType::Any)],
            &[],
            json!({ "mode": "array" }),
        ),
        Arc::new(SyncNode(merge)),
    );
    registry.register(
        definition(
            "data.filter",
            "Filter",
            Data,
            "Routes the payload to `output` when it matches, otherwise `rejected`.",
            vec![Port::input("input", "Input", DataType::Any)],
            vec![
                Port::output("output", "Matched", DataType::Any),
                Port::output("rejected", "Rejected", DataType::Any),
            ],
            &[],
            json!({ "field": "status", "equals": "ok" }),
        ),
        Arc::new(SyncNode(filter)),
    );

    // Logic
    registry.register(
        definition(
            "logic.if",
            "If",
            Logic,
            "Branches on a comparison of a field or the whole payload.",
            vec![Port::input("input", "Input", DataType::Any)],
            vec![
                Port::output("true", "True", DataType::Any),
                Port::output("false", "False", DataType::Any),
            ],
            &[],
            json!({ "field": "count", "operator": "gt", "value": 0 }),
        ),
        Arc::new(SyncNode(if_node)),
    );
    registry.register(
        definition(
            "logic.switch",
            "Switch",
            Logic,
            "Matches the payload against a list of cases.",
            vec![Port::input("input", "Input", DataType::Any)],
            vec![
                Port::output("match", "Matched", DataType::Any),
                Port::output("default", "Default", DataType::Any),
            ],
            &[],
            json!({ "field": "kind", "cases": [{ "equals": "a" }] }),
        ),
        Arc::new(SyncNode(switch)),
    );
    registry.register(
        definition(
            "logic.delay",
            "Delay",
            Logic,
            "Waits a number of milliseconds, then passes the payload through.",
            vec![Port::input("input", "Input", DataType::Any)],
            vec![Port::output("output", "Output", DataType::Any)],
            &["ms"],
            json!({ "ms": 100 }),
        ),
        Arc::new(DelayNode),
    );

    // File
    registry.register(
        definition(
            "file.read_file",
            "Read File",
            File,
            "Reads a UTF-8 text file inside the workspace.",
            vec![],
            vec![Port::output("output", "Content", DataType::String)],
            &["path"],
            json!({ "path": "notes.txt" }),
        ),
        Arc::new(SyncNode(read_file)),
    );
    registry.register(
        definition(
            "file.write_file",
            "Write File",
            File,
            "Writes text to a file inside the workspace.",
            vec![Port::input("input", "Content", DataType::Any)],
            vec![Port::output("output", "Result", DataType::Object)],
            &["path"],
            json!({ "path": "out/result.txt" }),
        ),
        Arc::new(SyncNode(write_file)),
    );
    registry.register(
        definition(
            "file.list_directory",
            "List Directory",
            File,
            "Lists entries of a directory inside the workspace.",
            vec![],
            vec![Port::output("output", "Entries", DataType::Array)],
            &["path"],
            json!({ "path": "." }),
        ),
        Arc::new(SyncNode(list_directory)),
    );
    registry.register(
        definition(
            "file.copy_move",
            "Copy / Move File",
            File,
            "Copies or moves a file inside the workspace.",
            vec![],
            vec![Port::output("output", "Result", DataType::Object)],
            &["from", "to"],
            json!({ "from": "a.txt", "to": "b.txt", "operation": "copy" }),
        ),
        Arc::new(SyncNode(copy_move_file)),
    );

    // Utility
    registry.register(
        definition(
            "utility.uuid",
            "UUID",
            Utility,
            "Generates a random UUID v4.",
            vec![],
            vec![Port::output("output", "UUID", DataType::Object)],
            &[],
            json!({}),
        ),
        Arc::new(SyncNode(uuid_node)),
    );
    registry.register(
        definition(
            "utility.date_time",
            "Date / Time",
            Utility,
            "Provides the current date and time.",
            vec![],
            vec![Port::output("output", "Now", DataType::Object)],
            &[],
            json!({}),
        ),
        Arc::new(SyncNode(date_time)),
    );
    registry.register(
        definition(
            "utility.string_ops",
            "String Operations",
            Utility,
            "Uppercase, lowercase, trim, replace, split or measure text.",
            vec![Port::input("input", "Text", DataType::Any)],
            vec![Port::output("output", "Result", DataType::Any)],
            &[],
            json!({ "operation": "uppercase" }),
        ),
        Arc::new(SyncNode(string_ops)),
    );
    registry.register(
        definition(
            "utility.number_ops",
            "Number Operations",
            Utility,
            "Adds, subtracts, multiplies, divides or compares two numbers.",
            vec![
                Port::input("a", "A", DataType::Number),
                Port::input("b", "B", DataType::Number),
            ],
            vec![Port::output("output", "Result", DataType::Number)],
            &[],
            json!({ "operation": "add", "a": 1, "b": 2 }),
        ),
        Arc::new(SyncNode(number_ops)),
    );

    // Script
    registry.register(
        definition(
            "script.javascript",
            "JavaScript Code",
            Script,
            "Runs JavaScript in a separate process. The body receives `input` and may return a value.",
            vec![Port::input("input", "Input", DataType::Any)],
            vec![Port::output("output", "Output", DataType::Any)],
            &["source"],
            json!({ "source": "return input.value * 2;" }),
        ),
        Arc::new(ScriptNode {
            language: ScriptLanguage::JavaScript,
        }),
    );
    registry.register(
        definition(
            "script.python",
            "Python Code",
            Script,
            "Runs Python in a separate process. Assign the result to `output`.",
            vec![Port::input("input", "Input", DataType::Any)],
            vec![Port::output("output", "Output", DataType::Any)],
            &["source"],
            json!({ "source": "output = input['value'] * 2" }),
        ),
        Arc::new(ScriptNode {
            language: ScriptLanguage::Python,
        }),
    );

    // Plugin
    registry.register(
        definition(
            "plugin.example",
            "Example Plugin Node",
            Plugin,
            "Demonstrates the plugin node contract: echoes a message with plugin metadata.",
            vec![Port::input("input", "Input", DataType::Any)],
            vec![Port::output("output", "Output", DataType::Any)],
            &[],
            json!({ "message": "hello from a plugin" }),
        ),
        Arc::new(SyncNode(plugin_example)),
    );

    // HTTP
    registry.register(
        definition(
            "http.request",
            "HTTP Request",
            Http,
            "Performs an HTTP request with a scheme allowlist, timeout and masked logging. HTTPS requires TLS support.",
            vec![Port::input("body", "Body", DataType::Any)],
            vec![
                Port::output("body", "Body", DataType::Json),
                Port::output("status", "Status", DataType::Number),
            ],
            &["url"],
            json!({ "url": "http://127.0.0.1:8080/health", "method": "GET" }),
        ),
        Arc::new(HttpRequestNode),
    );

    // Loop
    registry.register(
        definition(
            "logic.loop",
            "Loop (bounded)",
            Logic,
            "Iterates over an array with an explicit iteration cap. Refuses to run when the cap would be exceeded.",
            vec![Port::input("items", "Items", DataType::Array)],
            vec![
                Port::output("output", "Output", DataType::Any),
                Port::output("count", "Count", DataType::Number),
            ],
            &[],
            json!({ "operation": "sum", "max_iterations": 100 }),
        ),
        Arc::new(SyncNode(loop_node)),
    );

    // Database
    registry.register(
        definition(
            "database.sqlite_query",
            "SQLite Query",
            Database,
            "Runs a read-only, parameterised SQL query against a SQLite database inside the workspace.",
            vec![],
            vec![
                Port::output("rows", "Rows", DataType::Array),
                Port::output("row_count", "Row count", DataType::Number),
            ],
            &["path", "sql"],
            json!({ "path": "flowforge.db", "sql": "SELECT id, name FROM workflows WHERE id = ?", "params": ["id"] }),
        ),
        Arc::new(SqliteQueryNode),
    );
}

/// Cancellation helper re-exported for node tests.
pub fn cancellation() -> Cancellation {
    Cancellation::new()
}
