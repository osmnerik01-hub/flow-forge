//! Workflow execution engine.
//!
//! The engine is UI-independent: it consumes a domain [`Workflow`] and a
//! [`NodeRegistry`] and produces an [`ExecutionResult`], streaming
//! [`ExecutionEvent`]s to an optional sink. Nodes are scheduled in
//! topological waves so independent nodes can run concurrently within the
//! configured limit.

use crate::context::{
    now_rfc3339, Envelope, EventSink, ExecutionContext, ExecutionEvent, ExecutionLimits,
    ExecutionResult, ExecutionState, LogLevel, NodeExecutionRecord, NodeInput, NodeStatus,
};
use crate::domain::Workflow;
use crate::error::FlowForgeError;
use crate::graph::{topological_levels, validate};
use crate::registry::NodeRegistry;
use serde_json::Value;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::task::JoinSet;

/// Options for one execution.
#[derive(Clone)]
pub struct EngineOptions {
    pub limits: ExecutionLimits,
    pub workspace_root: PathBuf,
    pub event_sink: Option<EventSink>,
}

impl EngineOptions {
    pub fn new(workspace_root: impl Into<PathBuf>) -> Self {
        Self {
            limits: ExecutionLimits::default(),
            workspace_root: workspace_root.into(),
            event_sink: None,
        }
    }

    pub fn with_limits(mut self, limits: ExecutionLimits) -> Self {
        self.limits = limits;
        self
    }

    pub fn with_event_sink(mut self, sink: EventSink) -> Self {
        self.event_sink = Some(sink);
        self
    }
}

/// The workflow execution engine.
#[derive(Clone)]
pub struct Engine {
    registry: Arc<NodeRegistry>,
}

type OutputStore = HashMap<(String, String), Envelope>;

impl Engine {
    pub fn new(registry: Arc<NodeRegistry>) -> Self {
        Self { registry }
    }

    pub fn registry(&self) -> &NodeRegistry {
        &self.registry
    }

    /// Execute a workflow to completion.
    pub async fn execute(&self, workflow: &Workflow, options: EngineOptions) -> ExecutionResult {
        let started = Instant::now();
        let started_at = now_rfc3339();

        let ctx = Arc::new(
            ExecutionContext::new(workflow.id.clone(), options.workspace_root.clone())
                .with_limits(options.limits.clone()),
        );

        let emit = |event: ExecutionEvent| {
            if let Some(sink) = &options.event_sink {
                sink(event);
            }
        };

        emit(ExecutionEvent::WorkflowStarted {
            execution_id: ctx.execution_id.clone(),
            workflow_id: workflow.id.clone(),
            timestamp: now_rfc3339(),
            total_nodes: workflow.nodes.len(),
        });

        // Validate before running.
        let report = validate(workflow, &self.registry);
        if !report.is_valid() {
            let message = report
                .errors()
                .map(|e| e.message.clone())
                .collect::<Vec<_>>()
                .join("; ");
            return self.finish(
                &ctx,
                workflow,
                started,
                started_at,
                ExecutionState::Failed,
                Some(message),
                &options,
            );
        }

        let levels = match topological_levels(workflow) {
            Ok(levels) => levels,
            Err(err) => {
                return self.finish(
                    &ctx,
                    workflow,
                    started,
                    started_at,
                    ExecutionState::Failed,
                    Some(err.to_string()),
                    &options,
                );
            }
        };

        let mut store: OutputStore = HashMap::new();
        let mut records: HashMap<String, NodeExecutionRecord> = workflow
            .nodes
            .iter()
            .map(|n| {
                (
                    n.id.clone(),
                    NodeExecutionRecord {
                        node_id: n.id.clone(),
                        status: NodeStatus::Pending,
                        started_at: None,
                        finished_at: None,
                        duration_ms: 0,
                        attempts: 0,
                        outputs: HashMap::new(),
                        error: None,
                    },
                )
            })
            .collect();

        let mut final_state = ExecutionState::Succeeded;
        let mut workflow_error: Option<String> = None;
        let mut failed = false;

        'levels: for level in levels {
            if ctx.cancellation.is_cancelled() {
                final_state = ExecutionState::Cancelled;
                break;
            }
            if started.elapsed() > options.limits.workflow_timeout {
                final_state = ExecutionState::TimedOut;
                workflow_error = Some("workflow timed out".into());
                break;
            }

            // Nodes whose upstream failed are skipped.
            let runnable: Vec<String> = level
                .into_iter()
                .filter(|id| {
                    if failed {
                        mark_skipped(&mut records, id, "upstream node failed");
                        false
                    } else {
                        true
                    }
                })
                .collect();

            for chunk in runnable.chunks(options.limits.max_concurrency.max(1)) {
                let mut set: JoinSet<TaskOutcome> = JoinSet::new();
                for node_id in chunk {
                    let node = match workflow.node(node_id) {
                        Some(node) => node.clone(),
                        None => continue,
                    };
                    let executor = match self.registry.executor(&node.node_type) {
                        Some(exec) => exec,
                        None => {
                            mark_failed(
                                &mut records,
                                node_id,
                                format!("unknown node type '{}'", node.node_type),
                            );
                            failed = true;
                            continue;
                        }
                    };
                    let input = build_input(workflow, &store, node_id, &node.config);
                    let ctx = ctx.clone();
                    let limits = options.limits.clone();
                    let node_id = node_id.clone();
                    set.spawn(async move { run_node(ctx, executor, node_id, input, limits).await });
                }

                while let Some(joined) = set.join_next().await {
                    match joined {
                        Ok(outcome) => {
                            let record = outcome.record;
                            let node_id = record.node_id.clone();
                            match record.status {
                                NodeStatus::Succeeded => {
                                    for (port, envelope) in &record.outputs {
                                        store.insert(
                                            (node_id.clone(), port.clone()),
                                            envelope.clone(),
                                        );
                                    }
                                }
                                NodeStatus::Failed | NodeStatus::TimedOut => {
                                    failed = true;
                                    if workflow_error.is_none() {
                                        workflow_error = record.error.clone();
                                    }
                                }
                                NodeStatus::Cancelled => {
                                    final_state = ExecutionState::Cancelled;
                                }
                                _ => {}
                            }
                            records.insert(node_id, record);
                        }
                        Err(join_error) => {
                            failed = true;
                            workflow_error = Some(format!("node task panicked: {join_error}"));
                        }
                    }
                }

                if final_state == ExecutionState::Cancelled {
                    break 'levels;
                }
            }

            if failed {
                final_state = ExecutionState::Failed;
            }
        }

        // Mark anything never executed.
        for record in records.values_mut() {
            if record.status == NodeStatus::Pending {
                record.status = if final_state == ExecutionState::Cancelled {
                    NodeStatus::Cancelled
                } else {
                    NodeStatus::Skipped
                };
            }
        }

        self.finish(
            &ctx,
            workflow,
            started,
            started_at,
            final_state,
            workflow_error,
            &options,
        )
        .with_records(records)
    }

    fn finish(
        &self,
        ctx: &ExecutionContext,
        workflow: &Workflow,
        started: Instant,
        started_at: String,
        state: ExecutionState,
        error: Option<String>,
        options: &EngineOptions,
    ) -> ExecutionResult {
        let duration_ms = started.elapsed().as_millis() as u64;
        if let Some(sink) = &options.event_sink {
            sink(ExecutionEvent::WorkflowFinished {
                execution_id: ctx.execution_id.clone(),
                state,
                duration_ms,
                error: error.clone(),
                timestamp: now_rfc3339(),
            });
        }
        ExecutionResult {
            execution_id: ctx.execution_id.clone(),
            workflow_id: workflow.id.clone(),
            state,
            started_at,
            finished_at: now_rfc3339(),
            duration_ms,
            nodes: Vec::new(),
            logs: ctx.logs_snapshot(),
            error,
            variables: ctx.variables_snapshot(),
        }
    }
}

trait WithRecords {
    fn with_records(self, records: HashMap<String, NodeExecutionRecord>) -> Self;
}

impl WithRecords for ExecutionResult {
    fn with_records(mut self, records: HashMap<String, NodeExecutionRecord>) -> Self {
        let mut nodes: Vec<NodeExecutionRecord> = records.into_values().collect();
        nodes.sort_by(|a, b| a.node_id.cmp(&b.node_id));
        self.nodes = nodes;
        self
    }
}

struct TaskOutcome {
    record: NodeExecutionRecord,
}

async fn run_node(
    ctx: Arc<ExecutionContext>,
    executor: Arc<dyn crate::registry::NodeExecutor>,
    node_id: String,
    input: NodeInput,
    limits: ExecutionLimits,
) -> TaskOutcome {
    let started = Instant::now();
    let started_at = now_rfc3339();
    let mut attempts = 0;
    let mut last_error: Option<FlowForgeError> = None;

    loop {
        attempts += 1;
        if ctx.cancellation.is_cancelled() {
            return TaskOutcome {
                record: NodeExecutionRecord {
                    node_id,
                    status: NodeStatus::Cancelled,
                    started_at: Some(started_at),
                    finished_at: None,
                    duration_ms: started.elapsed().as_millis() as u64,
                    attempts,
                    outputs: HashMap::new(),
                    error: Some("execution cancelled".into()),
                },
            };
        }

        let future = executor.execute(&ctx, input.clone());
        let outcome = tokio::select! {
            _ = ctx.cancellation.cancelled() => Err(FlowForgeError::Cancelled),
            result = tokio::time::timeout(limits.node_timeout, future) => match result {
                Ok(inner) => inner,
                Err(_) => Err(FlowForgeError::Timeout { node: node_id.clone(), timeout_ms: limits.node_timeout.as_millis() as u64 }),
            }
        };

        match outcome {
            Ok(mut output) => {
                let mut size_error = None;
                for envelope in output.ports.values_mut() {
                    *envelope = envelope.clone().produced_by(&node_id);
                    if let Err(err) = envelope.enforce_size_limit(limits.max_output_bytes) {
                        size_error = Some(err);
                        break;
                    }
                }
                if let Some(err) = size_error {
                    last_error = Some(err);
                } else {
                    return TaskOutcome {
                        record: NodeExecutionRecord {
                            node_id,
                            status: NodeStatus::Succeeded,
                            started_at: Some(started_at),
                            finished_at: Some(now_rfc3339()),
                            duration_ms: started.elapsed().as_millis() as u64,
                            attempts,
                            outputs: output.ports,
                            error: None,
                        },
                    };
                }
            }
            Err(err) => {
                last_error = Some(err);
            }
        }

        let fatal = matches!(
            &last_error,
            Some(FlowForgeError::Cancelled) | Some(FlowForgeError::Timeout { .. })
        );
        if fatal || attempts > limits.max_retries {
            break;
        }
        // Backoff before retrying.
        tokio::time::sleep(Duration::from_millis(50 * attempts as u64)).await;
    }

    let err = last_error.unwrap_or_else(|| FlowForgeError::Other("unknown node error".into()));
    let status = match &err {
        FlowForgeError::Cancelled => NodeStatus::Cancelled,
        FlowForgeError::Timeout { .. } => NodeStatus::TimedOut,
        _ => NodeStatus::Failed,
    };
    TaskOutcome {
        record: NodeExecutionRecord {
            node_id,
            status,
            started_at: Some(started_at),
            finished_at: Some(now_rfc3339()),
            duration_ms: started.elapsed().as_millis() as u64,
            attempts,
            outputs: HashMap::new(),
            error: Some(err.to_string()),
        },
    }
}

fn mark_skipped(records: &mut HashMap<String, NodeExecutionRecord>, node_id: &str, reason: &str) {
    if let Some(record) = records.get_mut(node_id) {
        if record.status == NodeStatus::Pending {
            record.status = NodeStatus::Skipped;
            record.error = Some(reason.to_string());
        }
    }
}

fn mark_failed(records: &mut HashMap<String, NodeExecutionRecord>, node_id: &str, reason: String) {
    if let Some(record) = records.get_mut(node_id) {
        record.status = NodeStatus::Failed;
        record.error = Some(reason);
    }
}

/// Build a node input by collecting upstream outputs. Multiple edges into the
/// same input port are merged into an array.
fn build_input(
    workflow: &Workflow,
    store: &OutputStore,
    node_id: &str,
    config: &Value,
) -> NodeInput {
    let mut ports: HashMap<String, Envelope> = HashMap::new();
    for edge in workflow.edges.iter().filter(|e| e.target == node_id) {
        let key = (edge.source.clone(), edge.source_port.clone());
        if let Some(envelope) = store.get(&key) {
            match ports.get(&edge.target_port) {
                Some(existing) => {
                    let merged = match existing.data.clone() {
                        Value::Array(mut items) => {
                            items.push(envelope.data.clone());
                            items
                        }
                        other => vec![other, envelope.data.clone()],
                    };
                    ports.insert(
                        edge.target_port.clone(),
                        Envelope::json(Value::Array(merged)),
                    );
                }
                None => {
                    ports.insert(edge.target_port.clone(), envelope.clone());
                }
            }
        }
    }
    NodeInput {
        node_id: node_id.to_string(),
        config: config.clone(),
        ports,
    }
}

/// Convenience: emit a log event.
pub fn log_event(
    sink: &EventSink,
    execution_id: &str,
    node_id: Option<&str>,
    level: LogLevel,
    message: impl Into<String>,
) {
    sink(ExecutionEvent::Log {
        execution_id: execution_id.to_string(),
        node_id: node_id.map(str::to_string),
        level,
        message: message.into(),
        timestamp: now_rfc3339(),
    });
}

/// Execute a workflow with a freshly built default registry.
pub async fn execute_default(workflow: &Workflow, options: EngineOptions) -> ExecutionResult {
    let engine = Engine::new(Arc::new(NodeRegistry::with_builtins()));
    engine.execute(workflow, options).await
}

/// Helper for tests and callers that want a result error message.
pub fn result_error(result: &ExecutionResult) -> Option<&str> {
    result.error.as_deref()
}
