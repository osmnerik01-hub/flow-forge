//! Tauri commands: the typed contract between the React UI and the Rust core.

use crate::context::{ExecutionEvent, ExecutionResult};
use crate::domain::Workflow;
use crate::error::Result;
use crate::execution::{Engine, EngineOptions};
use crate::graph::{validate, ValidationReport};
use crate::nodes::register_plugin_nodes;
use crate::persistence::{ExecutionSummary, WorkflowRepository, WorkflowSummary};
use crate::plugins::{DiscoveredPlugin, PluginManager};
use crate::registry::{NodeDefinition, NodeRegistry};
use serde::Serialize;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use tauri::{AppHandle, Emitter, State};

/// Shared application state managed by Tauri.
pub struct AppState {
    /// Registry is swapped atomically when plugins are enabled or disabled.
    registry: Mutex<Arc<NodeRegistry>>,
    plugins: Mutex<PluginManager>,
    pub repository: WorkflowRepository,
    pub workspace_root: PathBuf,
}

impl AppState {
    pub fn new(
        registry: NodeRegistry,
        plugins: PluginManager,
        repository: WorkflowRepository,
        workspace_root: PathBuf,
    ) -> Self {
        Self {
            registry: Mutex::new(Arc::new(registry)),
            plugins: Mutex::new(plugins),
            repository,
            workspace_root,
        }
    }

    fn registry(&self) -> Arc<NodeRegistry> {
        self.registry.lock().expect("registry lock").clone()
    }

    fn plugin_manager(&self) -> MutexGuard<'_, PluginManager> {
        self.plugins.lock().expect("plugin lock")
    }
}

/// Rebuild the node registry from built-ins plus every enabled plugin.
fn rebuild_registry(state: &AppState) {
    let enabled: Vec<DiscoveredPlugin> = {
        let manager = state.plugin_manager();
        manager.enabled_plugins().into_iter().cloned().collect()
    };
    let mut registry = NodeRegistry::with_builtins();
    register_plugin_nodes(&mut registry, &enabled);
    *state.registry.lock().expect("registry lock") = Arc::new(registry);
}

// ---------------------------------------------------------------------------
// Node and workflow commands
// ---------------------------------------------------------------------------

/// All node types available in this build (built-in and enabled plugin nodes).
#[tauri::command]
pub fn node_definitions(state: State<'_, AppState>) -> Vec<NodeDefinition> {
    state
        .registry()
        .definitions()
        .into_iter()
        .cloned()
        .collect()
}

/// Validate a workflow and return the full report.
#[tauri::command]
pub fn validate_workflow(workflow: Workflow, state: State<'_, AppState>) -> ValidationReport {
    let registry = state.registry();
    validate(&workflow, &registry)
}

/// Execute a workflow and stream events to the UI.
#[tauri::command]
pub async fn run_workflow(
    app: AppHandle,
    workflow: Workflow,
    state: State<'_, AppState>,
) -> Result<ExecutionResult> {
    let execution_id = uuid::Uuid::new_v4().to_string();
    let sink_id = execution_id.clone();
    let sink: crate::context::EventSink = Arc::new(move |event: ExecutionEvent| {
        let _ = app.emit(&format!("execution:{sink_id}"), &event);
        let _ = app.emit("execution:event", &event);
    });

    let engine = Engine::new(state.registry());
    let options = EngineOptions::new(state.workspace_root.clone()).with_event_sink(sink);
    let mut result = engine.execute(&workflow, options).await;
    // Keep the pre-generated id so the UI can correlate events.
    result.execution_id = execution_id;
    state.repository.save_execution(&result).await?;
    Ok(result)
}

/// Save (insert or update) a workflow.
#[tauri::command]
pub async fn save_workflow(workflow: Workflow, state: State<'_, AppState>) -> Result<()> {
    workflow.check_schema_version()?;
    state.repository.save(&workflow).await
}

/// Load a workflow by id.
#[tauri::command]
pub async fn load_workflow(id: String, state: State<'_, AppState>) -> Result<Option<Workflow>> {
    state.repository.get(&id).await
}

/// List saved workflows.
#[tauri::command]
pub async fn list_workflows(state: State<'_, AppState>) -> Result<Vec<WorkflowSummary>> {
    state.repository.list().await
}

/// Delete a workflow.
#[tauri::command]
pub async fn delete_workflow(id: String, state: State<'_, AppState>) -> Result<bool> {
    state.repository.delete(&id).await
}

/// Execution history.
#[tauri::command]
pub async fn list_executions(
    workflow_id: Option<String>,
    state: State<'_, AppState>,
) -> Result<Vec<ExecutionSummary>> {
    state.repository.list_executions(workflow_id.as_deref()).await
}

/// Full execution document for the inspector.
#[tauri::command]
pub async fn get_execution(
    execution_id: String,
    state: State<'_, AppState>,
) -> Result<Option<ExecutionResult>> {
    state.repository.get_execution(&execution_id).await
}

// ---------------------------------------------------------------------------
// Plugin commands
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
pub struct PluginNodeView {
    pub type_id: String,
    pub name: String,
    pub description: String,
    pub handler: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PluginView {
    pub id: String,
    pub name: String,
    pub version: String,
    pub api_version: u32,
    pub description: String,
    pub author: String,
    pub directory: String,
    pub compatible: bool,
    pub enabled: bool,
    pub nodes: Vec<PluginNodeView>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PluginDiscoveryView {
    pub plugins: Vec<PluginView>,
    pub problems: Vec<String>,
}

fn plugin_view(plugin: &DiscoveredPlugin, enabled: bool) -> PluginView {
    let manifest = &plugin.manifest;
    PluginView {
        id: manifest.id.clone(),
        name: manifest.name.clone(),
        version: manifest.version.clone(),
        api_version: manifest.api_version,
        description: manifest.description.clone(),
        author: manifest.author.clone(),
        directory: plugin.directory.to_string_lossy().into_owned(),
        compatible: manifest.is_compatible(),
        enabled,
        nodes: manifest
            .nodes
            .iter()
            .map(|node| PluginNodeView {
                type_id: node.type_id.clone(),
                name: node.name.clone(),
                description: node.description.clone(),
                handler: node.handler.clone(),
            })
            .collect(),
    }
}

/// Scan the workspace `plugins/` directory for plugin manifests.
#[tauri::command]
pub fn discover_plugins(state: State<'_, AppState>) -> PluginDiscoveryView {
    let mut manager = state.plugin_manager();
    let report = manager.discover(&state.workspace_root.join("plugins"));
    let plugins = manager
        .all_plugins()
        .into_iter()
        .map(|plugin| plugin_view(plugin, manager.is_enabled(&plugin.manifest.id)))
        .collect();
    PluginDiscoveryView {
        plugins,
        problems: report.problems,
    }
}

/// List known plugins and their state.
#[tauri::command]
pub fn list_plugins(state: State<'_, AppState>) -> Vec<PluginView> {
    let manager = state.plugin_manager();
    manager
        .all_plugins()
        .into_iter()
        .map(|plugin| plugin_view(plugin, manager.is_enabled(&plugin.manifest.id)))
        .collect()
}

/// Enable a compatible plugin and register its nodes. Returns node type ids.
#[tauri::command]
pub fn enable_plugin(id: String, state: State<'_, AppState>) -> Result<Vec<String>> {
    {
        let mut manager = state.plugin_manager();
        manager.enable(&id)?;
    }
    rebuild_registry(state.inner());
    let manager = state.plugin_manager();
    Ok(manager
        .get(&id)
        .map(|plugin| {
            plugin
                .manifest
                .nodes
                .iter()
                .map(|node| node.type_id.clone())
                .collect()
        })
        .unwrap_or_default())
}

/// Disable a plugin. Its manifest and workflow data are preserved.
#[tauri::command]
pub fn disable_plugin(id: String, state: State<'_, AppState>) -> Result<()> {
    {
        let mut manager = state.plugin_manager();
        manager.disable(&id);
    }
    rebuild_registry(state.inner());
    Ok(())
}
