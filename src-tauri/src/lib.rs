//! FlowForge backend library: domain model, graph validation, execution
//! engine, built-in nodes, persistence and the Tauri command layer.

pub mod commands;
pub mod context;
pub mod domain;
pub mod error;
pub mod execution;
pub mod graph;
pub mod nodes;
pub mod persistence;
pub mod plugins;
pub mod registry;
pub mod scripting;

pub use context::{Envelope, ExecutionEvent, ExecutionResult, ExecutionState, NodeStatus};
pub use domain::{DataType, Edge, NodeInstance, Port, Workflow};
pub use error::{FlowForgeError, Result};
pub use execution::{Engine, EngineOptions};
pub use registry::{NodeCategory, NodeDefinition, NodeExecutor, NodeRegistry};

use commands::AppState;
use persistence::WorkflowRepository;
use plugins::PluginManager;
use std::path::PathBuf;
use tauri::Manager;

/// Launch the FlowForge desktop application.
pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
            let data_dir = app
                .path()
                .app_data_dir()
                .unwrap_or_else(|_| std::env::temp_dir().join("flowforge"));
            std::fs::create_dir_all(&data_dir)?;
            let db_path = data_dir.join("flowforge.db");
            let url = format!(
                "sqlite:{}?mode=rwc",
                db_path.to_string_lossy().replace('\\', "/")
            );
            let repository = tauri::async_runtime::block_on(WorkflowRepository::connect(&url))?;
            let workspace_root = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
            let mut plugins = PluginManager::new();
            let plugins_dir = workspace_root.join("plugins");
            if plugins_dir.is_dir() {
                // Discover only; plugins are never enabled automatically.
                let _ = plugins.discover(&plugins_dir);
            }
            app.manage(AppState::new(
                NodeRegistry::with_builtins(),
                plugins,
                repository,
                workspace_root,
            ));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::node_definitions,
            commands::validate_workflow,
            commands::run_workflow,
            commands::save_workflow,
            commands::load_workflow,
            commands::list_workflows,
            commands::delete_workflow,
            commands::list_executions,
            commands::get_execution,
            commands::discover_plugins,
            commands::list_plugins,
            commands::enable_plugin,
            commands::disable_plugin,
        ])
        .run(tauri::generate_context!())
        .expect("error while running FlowForge");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::context::{ExecutionContext, LogLevel, NodeInput, NodeOutput};
    use crate::execution::EngineOptions;
    use crate::graph::{topological_levels, validate};
    use crate::registry::NodeRegistry;
    use async_trait::async_trait;
    use serde_json::{json, Value};
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    fn node(id: &str, ty: &str, config: Value) -> NodeInstance {
        NodeInstance {
            id: id.into(),
            node_type: ty.into(),
            label: id.into(),
            config,
            position: None,
        }
    }

    fn edge(id: &str, source: &str, source_port: &str, target: &str, target_port: &str) -> Edge {
        Edge {
            id: id.into(),
            source: source.into(),
            source_port: source_port.into(),
            target: target.into(),
            target_port: target_port.into(),
        }
    }

    fn workflow(nodes: Vec<NodeInstance>, edges: Vec<Edge>) -> Workflow {
        let mut wf = Workflow::new("test workflow");
        wf.nodes = nodes;
        wf.edges = edges;
        wf
    }

    fn temp_dir() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("flowforge-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    async fn run(workflow: &Workflow, registry: NodeRegistry, dir: &Path) -> ExecutionResult {
        Engine::new(Arc::new(registry))
            .execute(workflow, EngineOptions::new(dir.to_path_buf()))
            .await
    }

    #[test]
    fn builtin_registry_covers_core_categories() {
        let registry = NodeRegistry::with_builtins();
        assert!(registry.len() >= 15, "expected a useful node library");
        for type_id in [
            "trigger.manual",
            "data.set_variable",
            "data.json_parse",
            "logic.if",
            "logic.delay",
            "file.read_file",
            "utility.uuid",
            "script.javascript",
            "script.python",
            "plugin.example",
        ] {
            assert!(registry.has(type_id), "missing builtin {type_id}");
        }
        assert!(registry
            .definition("logic.if")
            .unwrap()
            .output("true")
            .is_some());
    }

    #[test]
    fn validation_detects_cycle() {
        let wf = workflow(
            vec![
                node("a", "data.set_variable", json!({ "name": "a" })),
                node("b", "data.set_variable", json!({ "name": "b" })),
            ],
            vec![
                edge("e1", "a", "output", "b", "input"),
                edge("e2", "b", "output", "a", "input"),
            ],
        );
        let report = validate(&wf, &NodeRegistry::with_builtins());
        assert!(!report.is_valid());
        assert!(report.errors().any(|i| i.code == "cycle"));
    }

    #[test]
    fn validation_detects_type_mismatch() {
        let wf = workflow(
            vec![
                node("file", "file.read_file", json!({ "path": "a.txt" })),
                node("num", "utility.number_ops", json!({ "operation": "add" })),
            ],
            vec![edge("e1", "file", "output", "num", "a")],
        );
        let report = validate(&wf, &NodeRegistry::with_builtins());
        assert!(!report.is_valid());
        assert!(report.errors().any(|i| i.code == "type_mismatch"));
    }

    #[test]
    fn topological_levels_group_independent_nodes() {
        let wf = workflow(
            vec![
                node("a", "data.set_variable", json!({ "name": "a" })),
                node("b", "data.set_variable", json!({ "name": "b" })),
                node("c", "data.set_variable", json!({ "name": "c" })),
            ],
            vec![
                edge("e1", "a", "output", "c", "input"),
                edge("e2", "b", "output", "c", "input"),
            ],
        );
        let levels = topological_levels(&wf).unwrap();
        assert_eq!(levels.len(), 2);
        let mut first = levels[0].clone();
        first.sort();
        assert_eq!(first, vec!["a".to_string(), "b".to_string()]);
        assert_eq!(levels[1], vec!["c".to_string()]);
    }

    #[tokio::test]
    async fn chain_executes_and_passes_data() {
        let dir = temp_dir();
        let wf = workflow(
            vec![
                node("t", "trigger.manual", json!({ "payload": 10 })),
                node(
                    "n",
                    "utility.number_ops",
                    json!({ "operation": "add", "b": 5 }),
                ),
            ],
            vec![edge("e1", "t", "output", "n", "a")],
        );
        let result = run(&wf, NodeRegistry::with_builtins(), &dir).await;
        assert_eq!(
            result.state,
            ExecutionState::Succeeded,
            "{:?}",
            result.error
        );
        let record = result.node("n").unwrap();
        assert_eq!(record.status, NodeStatus::Succeeded);
        assert_eq!(record.outputs["output"].data.as_f64(), Some(15.0));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn failing_node_marks_downstream_skipped() {
        let dir = temp_dir();
        let wf = workflow(
            vec![
                node("t", "trigger.manual", json!({ "payload": 10 })),
                node(
                    "n",
                    "utility.number_ops",
                    json!({ "operation": "divide", "b": 0 }),
                ),
                node("s", "data.set_variable", json!({ "name": "x" })),
            ],
            vec![
                edge("e1", "t", "output", "n", "a"),
                edge("e2", "n", "output", "s", "input"),
            ],
        );
        let result = run(&wf, NodeRegistry::with_builtins(), &dir).await;
        assert_eq!(result.state, ExecutionState::Failed);
        assert_eq!(result.node("n").unwrap().status, NodeStatus::Failed);
        assert_eq!(result.node("s").unwrap().status, NodeStatus::Skipped);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn set_variable_updates_execution_scope() {
        let dir = temp_dir();
        let wf = workflow(
            vec![
                node(
                    "t",
                    "trigger.manual",
                    json!({ "payload": { "hello": "world" } }),
                ),
                node("s", "data.set_variable", json!({ "name": "greeting" })),
            ],
            vec![edge("e1", "t", "output", "s", "input")],
        );
        let result = run(&wf, NodeRegistry::with_builtins(), &dir).await;
        assert_eq!(result.state, ExecutionState::Succeeded);
        assert_eq!(result.variables["greeting"], json!({ "hello": "world" }));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn file_nodes_roundtrip_in_workspace() {
        let dir = temp_dir();
        let registry = NodeRegistry::with_builtins();

        let write = workflow(
            vec![node(
                "w",
                "file.write_file",
                json!({ "path": "sub/data.txt", "content": "hello flowforge" }),
            )],
            vec![],
        );
        let result = run(&write, NodeRegistry::with_builtins(), &dir).await;
        assert_eq!(
            result.state,
            ExecutionState::Succeeded,
            "{:?}",
            result.error
        );
        assert!(dir.join("sub/data.txt").exists());

        let read = workflow(
            vec![node(
                "r",
                "file.read_file",
                json!({ "path": "sub/data.txt" }),
            )],
            vec![],
        );
        let result = run(&read, registry, &dir).await;
        assert_eq!(result.state, ExecutionState::Succeeded);
        assert_eq!(
            result.node("r").unwrap().outputs["output"].data,
            json!("hello flowforge")
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn path_traversal_is_blocked() {
        let dir = temp_dir();
        let wf = workflow(
            vec![node(
                "r",
                "file.read_file",
                json!({ "path": "../outside.txt" }),
            )],
            vec![],
        );
        let result = run(&wf, NodeRegistry::with_builtins(), &dir).await;
        assert_eq!(result.state, ExecutionState::Failed);
        let error = result.node("r").unwrap().error.clone().unwrap_or_default();
        assert!(
            error.contains("permission denied"),
            "unexpected error: {error}"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    struct FlakyNode {
        attempts: Arc<AtomicUsize>,
    }

    #[async_trait]
    impl NodeExecutor for FlakyNode {
        async fn execute(&self, _ctx: &ExecutionContext, _input: NodeInput) -> Result<NodeOutput> {
            let attempt = self.attempts.fetch_add(1, Ordering::SeqCst) + 1;
            if attempt < 2 {
                return Err(FlowForgeError::Other("transient failure".into()));
            }
            Ok(NodeOutput::new().with("output", Envelope::json(json!({ "ok": true }))))
        }
    }

    struct CancelNode;

    #[async_trait]
    impl NodeExecutor for CancelNode {
        async fn execute(&self, ctx: &ExecutionContext, _input: NodeInput) -> Result<NodeOutput> {
            ctx.cancellation.cancel();
            tokio::time::sleep(std::time::Duration::from_secs(5)).await;
            Ok(NodeOutput::new())
        }
    }

    fn custom_definition(type_id: &str) -> NodeDefinition {
        NodeDefinition {
            type_id: type_id.into(),
            name: type_id.into(),
            description: String::new(),
            category: NodeCategory::Utility,
            version: 1,
            inputs: vec![],
            outputs: vec![Port::output("output", "Out", DataType::Any)],
            config_schema: json!({}),
            example: json!({}),
        }
    }

    #[tokio::test]
    async fn retry_policy_recovers_transient_failure() {
        let dir = temp_dir();
        let attempts = Arc::new(AtomicUsize::new(0));
        let mut registry = NodeRegistry::new();
        registry.register(
            custom_definition("test.flaky"),
            Arc::new(FlakyNode {
                attempts: attempts.clone(),
            }),
        );
        let wf = workflow(vec![node("f", "test.flaky", json!({}))], vec![]);
        let mut options = EngineOptions::new(dir.to_path_buf());
        options.limits.max_retries = 2;
        let result = Engine::new(Arc::new(registry)).execute(&wf, options).await;
        assert_eq!(result.state, ExecutionState::Succeeded);
        assert_eq!(result.node("f").unwrap().attempts, 2);
        assert_eq!(attempts.load(Ordering::SeqCst), 2);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn cancellation_stops_execution() {
        let dir = temp_dir();
        let mut registry = NodeRegistry::new();
        registry.register(custom_definition("test.cancel"), Arc::new(CancelNode));
        let wf = workflow(vec![node("c", "test.cancel", json!({}))], vec![]);
        let result = run(&wf, registry, &dir).await;
        assert_eq!(result.state, ExecutionState::Cancelled);
        assert_eq!(result.node("c").unwrap().status, NodeStatus::Cancelled);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn envelope_enforces_size_limit() {
        let envelope = Envelope::text("x".repeat(100));
        assert!(envelope.enforce_size_limit(50).is_err());
        assert!(envelope.enforce_size_limit(1000).is_ok());
    }

    #[test]
    fn workflow_roundtrips_through_json() {
        let mut wf = workflow(vec![node("t", "trigger.manual", json!({}))], vec![]);
        wf.metadata.tags = vec!["demo".into()];
        let encoded = serde_json::to_string(&wf).unwrap();
        let decoded: Workflow = serde_json::from_str(&encoded).unwrap();
        assert_eq!(wf, decoded);
    }

    #[test]
    fn unsupported_schema_version_is_rejected() {
        let mut wf = Workflow::new("future");
        wf.schema_version = 999;
        assert!(wf.check_schema_version().is_err());
    }

    #[tokio::test]
    async fn javascript_code_node_runs_in_subprocess() {
        let dir = temp_dir();
        let wf = workflow(
            vec![
                node("t", "trigger.manual", json!({ "payload": { "value": 21 } })),
                node("s", "script.javascript", json!({ "source": "return input.value * 2;" })),
            ],
            vec![edge("e1", "t", "output", "s", "input")],
        );
        let result = run(&wf, NodeRegistry::with_builtins(), &dir).await;
        assert_eq!(result.state, ExecutionState::Succeeded, "{:?}", result.error);
        assert_eq!(result.node("s").unwrap().outputs["output"].data, json!(42));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn javascript_code_node_reports_errors() {
        let dir = temp_dir();
        let wf = workflow(
            vec![node(
                "s",
                "script.javascript",
                json!({ "source": "throw new Error('boom from script');" }),
            )],
            vec![],
        );
        let result = run(&wf, NodeRegistry::with_builtins(), &dir).await;
        assert_eq!(result.state, ExecutionState::Failed);
        let error = result.node("s").unwrap().error.clone().unwrap_or_default();
        assert!(error.contains("boom from script"), "unexpected error: {error}");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn python_code_node_executes_or_reports_missing_runtime() {
        let dir = temp_dir();
        let wf = workflow(
            vec![node("p", "script.python", json!({ "source": "output = 6 * 7" }))],
            vec![],
        );
        let result = run(&wf, NodeRegistry::with_builtins(), &dir).await;
        let record = result.node("p").unwrap();
        match record.status {
            NodeStatus::Succeeded => assert_eq!(record.outputs["output"].data, json!(42)),
            NodeStatus::Failed => {
                let error = record.error.clone().unwrap_or_default();
                assert!(
                    error.contains("cannot start script runtime"),
                    "unexpected error: {error}"
                );
            }
            other => panic!("unexpected node status: {other:?}"),
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn python_code_node_reports_stack_trace() {
        let dir = temp_dir();
        let wf = workflow(
            vec![node(
                "p",
                "script.python",
                json!({ "source": "raise ValueError('python boom')" }),
            )],
            vec![],
        );
        let result = run(&wf, NodeRegistry::with_builtins(), &dir).await;
        assert_eq!(result.state, ExecutionState::Failed);
        let error = result.node("p").unwrap().error.clone().unwrap_or_default();
        assert!(
            error.contains("Traceback"),
            "expected a Python traceback, got: {error}"
        );
        assert!(error.contains("python boom"), "unexpected error: {error}");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn enabled_plugin_nodes_are_registered_and_executable() {
        let dir = temp_dir();
        let plugin_dir = dir.join("plugins/example-tools");
        std::fs::create_dir_all(plugin_dir.join("nodes")).unwrap();
        std::fs::write(
            plugin_dir.join("plugin.json"),
            serde_json::to_string(&json!({
                "id": "example-tools",
                "name": "Example Tools",
                "version": "0.1.0",
                "api_version": 1,
                "nodes": [{
                    "type_id": "example.greet",
                    "name": "Greeting",
                    "description": "Greets the input name.",
                    "handler": "nodes/greet.js"
                }]
            }))
            .unwrap(),
        )
        .unwrap();
        std::fs::write(
            plugin_dir.join("nodes/greet.js"),
            "return { greeting: 'Hello ' + (input && input.name ? input.name : 'world') };",
        )
        .unwrap();

        let mut manager = crate::plugins::PluginManager::new();
        manager.discover(&dir.join("plugins"));
        manager.enable("example-tools").unwrap();
        let enabled: Vec<_> = manager.enabled_plugins().into_iter().cloned().collect();
        let mut registry = NodeRegistry::with_builtins();
        crate::nodes::register_plugin_nodes(&mut registry, &enabled);
        assert!(registry.has("example.greet"));

        let wf = workflow(vec![node("g", "example.greet", json!({}))], vec![]);
        let result = run(&wf, registry, &dir).await;
        assert_eq!(result.state, ExecutionState::Succeeded, "{:?}", result.error);
        assert_eq!(
            result.node("g").unwrap().outputs["output"].data,
            json!({ "greeting": "Hello world" })
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn http_request_calls_server_and_masks_sensitive_headers() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let dir = temp_dir();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let captured = Arc::new(std::sync::Mutex::new(String::new()));
        let captured_clone = captured.clone();
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut buffer = [0u8; 4096];
            let read = socket.read(&mut buffer).await.unwrap();
            *captured_clone.lock().unwrap() = String::from_utf8_lossy(&buffer[..read]).to_string();
            let body = "{\"ok\":true}";
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            socket.write_all(response.as_bytes()).await.unwrap();
            socket.flush().await.unwrap();
        });

        let wf = workflow(
            vec![node(
                "h",
                "http.request",
                json!({
                    "url": format!("http://{address}/health?token=secret-value"),
                    "method": "GET",
                    "headers": { "Authorization": "Bearer super-secret", "Accept": "application/json" }
                }),
            )],
            vec![],
        );
        let result = run(&wf, NodeRegistry::with_builtins(), &dir).await;
        server.await.unwrap();

        assert_eq!(result.state, ExecutionState::Succeeded, "{:?}", result.error);
        let record = result.node("h").unwrap();
        assert_eq!(record.outputs["status"].data, json!(200));
        assert_eq!(record.outputs["body"].data, json!({ "ok": true }));

        let request = captured.lock().unwrap().clone();
        assert!(request.contains("Authorization: Bearer super-secret"));
        assert!(request.contains("GET /health?token=secret-value"));

        let logs = result
            .logs
            .iter()
            .map(|log| log.message.clone())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(logs.contains("***"), "expected masked values in logs: {logs}");
        assert!(!logs.contains("super-secret"), "authorization leaked: {logs}");
        assert!(!logs.contains("secret-value"), "query token leaked: {logs}");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn http_request_rejects_disallowed_scheme() {
        let dir = temp_dir();
        let wf = workflow(
            vec![node("h", "http.request", json!({ "url": "file:///C:/Windows/win.ini" }))],
            vec![],
        );
        let result = run(&wf, NodeRegistry::with_builtins(), &dir).await;
        assert_eq!(result.state, ExecutionState::Failed);
        let error = result.node("h").unwrap().error.clone().unwrap_or_default();
        assert!(error.contains("scheme") && error.contains("not allowed"), "{error}");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn loop_node_is_explicit_and_bounded() {
        let dir = temp_dir();
        let ok = workflow(
            vec![
                node("t", "trigger.manual", json!({ "payload": [1, 2, 3] })),
                node("l", "logic.loop", json!({ "operation": "sum", "max_iterations": 10 })),
            ],
            vec![edge("e1", "t", "output", "l", "items")],
        );
        let result = run(&ok, NodeRegistry::with_builtins(), &dir).await;
        assert_eq!(result.state, ExecutionState::Succeeded, "{:?}", result.error);
        let record = result.node("l").unwrap();
        assert_eq!(record.outputs["output"].data, json!(6.0));
        assert_eq!(record.outputs["count"].data, json!(3));

        let too_many = workflow(
            vec![
                node("t", "trigger.manual", json!({ "payload": [1, 2, 3] })),
                node("l", "logic.loop", json!({ "max_iterations": 2 })),
            ],
            vec![edge("e1", "t", "output", "l", "items")],
        );
        let result = run(&too_many, NodeRegistry::with_builtins(), &dir).await;
        assert_eq!(result.state, ExecutionState::Failed);
        assert!(result
            .node("l")
            .unwrap()
            .error
            .clone()
            .unwrap_or_default()
            .contains("max_iterations"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn sqlite_query_binds_parameters_and_is_read_only() {
        let dir = temp_dir();
        let db_path = dir.join("data.db");
        let url = format!(
            "sqlite:{}?mode=rwc",
            db_path.to_string_lossy().replace('\\', "/")
        );
        let repository = crate::persistence::WorkflowRepository::connect(&url)
            .await
            .unwrap();
        let saved = Workflow::new("Persisted");
        repository.save(&saved).await.unwrap();

        let wf = workflow(
            vec![node(
                "q",
                "database.sqlite_query",
                json!({
                    "path": "data.db",
                    "sql": "SELECT id, name FROM workflows WHERE id = ?",
                    "params": [saved.id]
                }),
            )],
            vec![],
        );
        let result = run(&wf, NodeRegistry::with_builtins(), &dir).await;
        assert_eq!(result.state, ExecutionState::Succeeded, "{:?}", result.error);
        let record = result.node("q").unwrap();
        assert_eq!(record.outputs["row_count"].data, json!(1));
        assert_eq!(record.outputs["rows"].data[0]["name"], json!("Persisted"));

        let write = workflow(
            vec![node(
                "q",
                "database.sqlite_query",
                json!({ "path": "data.db", "sql": "DELETE FROM workflows" }),
            )],
            vec![],
        );
        let result = run(&write, NodeRegistry::with_builtins(), &dir).await;
        assert_eq!(result.state, ExecutionState::Failed);
        assert!(result
            .node("q")
            .unwrap()
            .error
            .clone()
            .unwrap_or_default()
            .contains("query failed"));

        let escape = workflow(
            vec![node(
                "q",
                "database.sqlite_query",
                json!({ "path": "../outside.db", "sql": "SELECT 1" }),
            )],
            vec![],
        );
        let result = run(&escape, NodeRegistry::with_builtins(), &dir).await;
        assert_eq!(result.state, ExecutionState::Failed);
        assert!(result
            .node("q")
            .unwrap()
            .error
            .clone()
            .unwrap_or_default()
            .contains("permission denied"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn example_plugin_node_produces_envelope() {
        let dir = temp_dir();
        let wf = workflow(
            vec![node("p", "plugin.example", json!({ "message": "hi" }))],
            vec![],
        );
        let result = run(&wf, NodeRegistry::with_builtins(), &dir).await;
        assert_eq!(result.state, ExecutionState::Succeeded);
        assert_eq!(
            result.node("p").unwrap().outputs["output"].data,
            json!({ "plugin": "example-tools", "message": "hi", "input": null })
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    struct SlowNode;

    #[async_trait]
    impl NodeExecutor for SlowNode {
        async fn execute(&self, _ctx: &ExecutionContext, _input: NodeInput) -> Result<NodeOutput> {
            tokio::time::sleep(Duration::from_secs(5)).await;
            Ok(NodeOutput::new())
        }
    }

    #[tokio::test]
    async fn node_timeout_is_enforced() {
        let dir = temp_dir();
        let mut registry = NodeRegistry::new();
        registry.register(custom_definition("test.slow"), Arc::new(SlowNode));
        let wf = workflow(vec![node("s", "test.slow", json!({}))], vec![]);
        let mut options = EngineOptions::new(dir.to_path_buf());
        options.limits.node_timeout = Duration::from_millis(150);
        let result = Engine::new(Arc::new(registry)).execute(&wf, options).await;
        assert_eq!(result.state, ExecutionState::Failed);
        assert_eq!(result.node("s").unwrap().status, NodeStatus::TimedOut);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn absolute_path_outside_workspace_is_blocked() {
        let dir = temp_dir();
        let outside = std::env::temp_dir().join("flowforge-outside.txt");
        std::fs::write(&outside, "secret").unwrap();
        let wf = workflow(
            vec![node(
                "r",
                "file.read_file",
                json!({ "path": outside.to_string_lossy() }),
            )],
            vec![],
        );
        let result = run(&wf, NodeRegistry::with_builtins(), &dir).await;
        assert_eq!(result.state, ExecutionState::Failed);
        assert!(result
            .node("r")
            .unwrap()
            .error
            .clone()
            .unwrap_or_default()
            .contains("permission denied"));
        let _ = std::fs::remove_file(outside);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn large_graph_runs_under_threshold() {
        let dir = temp_dir();
        let mut nodes = vec![node("n0", "trigger.manual", json!({ "payload": 1 }))];
        let mut edges = Vec::new();
        for index in 1..150 {
            let previous = format!("n{}", index - 1);
            let id = format!("n{index}");
            nodes.push(node(&id, "data.set_variable", json!({ "name": id })));
            edges.push(edge(&format!("e{index}"), &previous, "output", &id, "input"));
        }
        let wf = workflow(nodes, edges);
        let started = Instant::now();
        let result = run(&wf, NodeRegistry::with_builtins(), &dir).await;
        let elapsed = started.elapsed();
        assert_eq!(result.state, ExecutionState::Succeeded);
        assert!(elapsed < Duration::from_secs(10), "150-node graph took {elapsed:?}");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn high_log_volume_stays_fast() {
        let ctx = ExecutionContext::new("wf", temp_dir());
        let started = Instant::now();
        for index in 0..10_000 {
            ctx.log(Some("n1"), LogLevel::Info, format!("log line {index}"));
        }
        let logs = ctx.logs_snapshot();
        let elapsed = started.elapsed();
        assert_eq!(logs.len(), 10_000);
        assert!(elapsed < Duration::from_secs(2), "logging 10k lines took {elapsed:?}");
    }

    #[test]
    fn validation_reports_missing_node_bad_config_and_unknown_type() {
        let wf = workflow(
            vec![
                node("a", "unknown.type", json!({})),
                node("b", "data.set_variable", json!({})),
            ],
            vec![edge("e1", "missing", "output", "b", "input")],
        );
        let report = validate(&wf, &NodeRegistry::with_builtins());
        assert!(!report.is_valid());
        let codes: Vec<&str> = report.errors().map(|issue| issue.code.as_str()).collect();
        assert!(codes.contains(&"unknown_node_type"), "codes: {codes:?}");
        assert!(codes.contains(&"missing_source"), "codes: {codes:?}");
        assert!(
            report
                .errors()
                .any(|issue| issue.code == "missing_config" && issue.node_id.as_deref() == Some("b")),
            "expected missing_config on node b"
        );
    }
}
