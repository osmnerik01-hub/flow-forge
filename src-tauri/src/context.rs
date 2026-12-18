//! Execution context, data envelopes, state machine and events.

use crate::error::{FlowForgeError, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Metadata describing an envelope payload.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct EnvelopeMetadata {
    pub content_type: String,
    pub size: usize,
    #[serde(default)]
    pub produced_by: Option<String>,
    pub timestamp: String,
}

/// Standard, typed data envelope exchanged between nodes.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Envelope {
    pub data: Value,
    pub metadata: EnvelopeMetadata,
}

impl Envelope {
    pub fn json(data: Value) -> Self {
        let size = serde_json::to_string(&data).map(|s| s.len()).unwrap_or(0);
        Self {
            data,
            metadata: EnvelopeMetadata {
                content_type: "application/json".into(),
                size,
                produced_by: None,
                timestamp: chrono::Utc::now().to_rfc3339(),
            },
        }
    }

    pub fn text(data: impl Into<String>) -> Self {
        let data = Value::String(data.into());
        let size = data.as_str().map(|s| s.len()).unwrap_or(0);
        Self {
            data,
            metadata: EnvelopeMetadata {
                content_type: "text/plain".into(),
                size,
                produced_by: None,
                timestamp: chrono::Utc::now().to_rfc3339(),
            },
        }
    }

    /// Attach the producing node id to the metadata.
    pub fn produced_by(mut self, node_id: &str) -> Self {
        self.metadata.produced_by = Some(node_id.to_string());
        self
    }

    /// Reject payloads larger than the configured limit.
    pub fn enforce_size_limit(&self, max_bytes: usize) -> Result<()> {
        if self.metadata.size > max_bytes {
            return Err(FlowForgeError::Other(format!(
                "node output is {} bytes which exceeds the limit of {} bytes",
                self.metadata.size, max_bytes
            )));
        }
        Ok(())
    }
}

/// Runtime limits applied to one workflow execution.
#[derive(Debug, Clone)]
pub struct ExecutionLimits {
    pub max_concurrency: usize,
    pub node_timeout: Duration,
    pub workflow_timeout: Duration,
    pub max_retries: u32,
    pub max_output_bytes: usize,
}

impl Default for ExecutionLimits {
    fn default() -> Self {
        Self {
            max_concurrency: 4,
            node_timeout: Duration::from_secs(30),
            workflow_timeout: Duration::from_secs(300),
            max_retries: 0,
            max_output_bytes: 8 * 1024 * 1024,
        }
    }
}

/// Cooperative cancellation flag shared with every node.
#[derive(Debug, Clone, Default)]
pub struct Cancellation {
    flag: Arc<AtomicBool>,
}

impl Cancellation {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cancel(&self) {
        self.flag.store(true, Ordering::SeqCst);
    }

    pub fn is_cancelled(&self) -> bool {
        self.flag.load(Ordering::SeqCst)
    }

    /// Await cancellation. Resolves as soon as the flag is observed.
    pub async fn cancelled(&self) {
        while !self.is_cancelled() {
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    }

    pub fn check(&self) -> Result<()> {
        if self.is_cancelled() {
            Err(FlowForgeError::Cancelled)
        } else {
            Ok(())
        }
    }
}

/// Shared state available to nodes during execution.
#[derive(Debug)]
pub struct ExecutionContext {
    pub execution_id: String,
    pub workflow_id: String,
    /// Root directory that file nodes are allowed to access.
    pub workspace_root: PathBuf,
    pub limits: ExecutionLimits,
    pub cancellation: Cancellation,
    variables: Mutex<HashMap<String, Value>>,
    logs: Mutex<Vec<NodeLog>>,
}

impl ExecutionContext {
    pub fn new(workflow_id: impl Into<String>, workspace_root: PathBuf) -> Self {
        Self {
            execution_id: uuid::Uuid::new_v4().to_string(),
            workflow_id: workflow_id.into(),
            workspace_root,
            limits: ExecutionLimits::default(),
            cancellation: Cancellation::new(),
            variables: Mutex::new(HashMap::new()),
            logs: Mutex::new(Vec::new()),
        }
    }

    pub fn with_limits(mut self, limits: ExecutionLimits) -> Self {
        self.limits = limits;
        self
    }

    pub fn set_variable(&self, key: impl Into<String>, value: Value) {
        self.variables.lock().unwrap().insert(key.into(), value);
    }

    pub fn get_variable(&self, key: &str) -> Option<Value> {
        self.variables.lock().unwrap().get(key).cloned()
    }

    pub fn variables_snapshot(&self) -> HashMap<String, Value> {
        self.variables.lock().unwrap().clone()
    }

    /// Append a log line. Sensitive values must be masked by the caller.
    pub fn log(&self, node_id: Option<&str>, level: LogLevel, message: impl Into<String>) {
        self.logs.lock().unwrap().push(NodeLog {
            timestamp: now_rfc3339(),
            node_id: node_id.map(str::to_string),
            level,
            message: message.into(),
        });
    }

    pub fn logs_snapshot(&self) -> Vec<NodeLog> {
        self.logs.lock().unwrap().clone()
    }

    /// Resolve a user supplied path, guaranteeing it stays inside the
    /// workspace root. Prevents path traversal.
    pub fn resolve_path(&self, requested: &str) -> Result<PathBuf> {
        let candidate = PathBuf::from(requested);
        let joined = if candidate.is_absolute() {
            candidate
        } else {
            self.workspace_root.join(candidate)
        };
        let normalized = normalize(&joined);
        let root = normalize(&self.workspace_root);
        if !normalized.starts_with(&root) {
            return Err(FlowForgeError::PathNotAllowed(requested.to_string()));
        }
        Ok(normalized)
    }
}

/// Lexically normalise a path (resolves `.` and `..` without touching disk).
fn normalize(path: &std::path::Path) -> PathBuf {
    use std::path::Component;
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// Data delivered to a node.
#[derive(Debug, Clone)]
pub struct NodeInput {
    pub node_id: String,
    pub config: Value,
    /// Envelopes keyed by the target input port id.
    pub ports: HashMap<String, Envelope>,
}

impl NodeInput {
    pub fn port(&self, id: &str) -> Option<&Envelope> {
        self.ports.get(id)
    }

    pub fn require_port(&self, id: &str) -> Result<&Envelope> {
        self.ports
            .get(id)
            .ok_or_else(|| FlowForgeError::NodeFailed {
                node: self.node_id.clone(),
                message: format!("missing required input port '{id}'"),
            })
    }
}

/// Data produced by a node, keyed by output port id.
#[derive(Debug, Clone, Default)]
pub struct NodeOutput {
    pub ports: HashMap<String, Envelope>,
}

impl NodeOutput {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with(mut self, port: &str, envelope: Envelope) -> Self {
        self.ports.insert(port.to_string(), envelope);
        self
    }

    pub fn insert(&mut self, port: &str, envelope: Envelope) {
        self.ports.insert(port.to_string(), envelope);
    }
}

/// Lifecycle state of an execution.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExecutionState {
    Queued,
    Running,
    Succeeded,
    Failed,
    Skipped,
    Cancelled,
    TimedOut,
}

/// Lifecycle state of a single node run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NodeStatus {
    Pending,
    Running,
    Succeeded,
    Failed,
    Skipped,
    Cancelled,
    TimedOut,
}

/// Log severity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LogLevel {
    Debug,
    Info,
    Warn,
    Error,
}

/// Per-node execution record.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NodeExecutionRecord {
    pub node_id: String,
    pub status: NodeStatus,
    pub started_at: Option<String>,
    pub finished_at: Option<String>,
    pub duration_ms: u64,
    pub attempts: u32,
    pub outputs: HashMap<String, Envelope>,
    pub error: Option<String>,
}

/// A log line captured during execution.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct NodeLog {
    pub timestamp: String,
    pub node_id: Option<String>,
    pub level: LogLevel,
    pub message: String,
}

/// Summary returned when a workflow execution completes.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExecutionResult {
    pub execution_id: String,
    pub workflow_id: String,
    pub state: ExecutionState,
    pub started_at: String,
    pub finished_at: String,
    pub duration_ms: u64,
    pub nodes: Vec<NodeExecutionRecord>,
    #[serde(default)]
    pub logs: Vec<NodeLog>,
    pub error: Option<String>,
    pub variables: HashMap<String, Value>,
}

impl ExecutionResult {
    pub fn node(&self, id: &str) -> Option<&NodeExecutionRecord> {
        self.nodes.iter().find(|n| n.node_id == id)
    }
}

/// Events streamed to observers (the UI) during execution.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ExecutionEvent {
    WorkflowStarted {
        execution_id: String,
        workflow_id: String,
        timestamp: String,
        total_nodes: usize,
    },
    NodeStarted {
        execution_id: String,
        node_id: String,
        timestamp: String,
    },
    NodeFinished {
        execution_id: String,
        node_id: String,
        status: NodeStatus,
        duration_ms: u64,
        error: Option<String>,
        timestamp: String,
    },
    Log {
        execution_id: String,
        node_id: Option<String>,
        level: LogLevel,
        message: String,
        timestamp: String,
    },
    WorkflowFinished {
        execution_id: String,
        state: ExecutionState,
        duration_ms: u64,
        error: Option<String>,
        timestamp: String,
    },
}

/// Observer callback used to stream events.
pub type EventSink = Arc<dyn Fn(ExecutionEvent) + Send + Sync>;

pub fn now_rfc3339() -> String {
    chrono::Utc::now().to_rfc3339()
}
