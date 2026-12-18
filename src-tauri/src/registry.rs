//! Node type registry and the shared node execution contract.

use crate::context::{ExecutionContext, NodeInput, NodeOutput};
use crate::domain::Port;
use crate::error::Result;
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Arc;

/// High level grouping used by the node library UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NodeCategory {
    Trigger,
    File,
    Data,
    Logic,
    Http,
    Utility,
    Database,
    Script,
    Plugin,
}

/// Static description of a node type.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NodeDefinition {
    pub type_id: String,
    pub name: String,
    pub description: String,
    pub category: NodeCategory,
    pub version: u32,
    pub inputs: Vec<Port>,
    pub outputs: Vec<Port>,
    /// JSON-schema-ish description of accepted configuration keys.
    pub config_schema: Value,
    pub example: Value,
}

impl NodeDefinition {
    pub fn input(&self, id: &str) -> Option<&Port> {
        self.inputs.iter().find(|p| p.id == id)
    }

    pub fn output(&self, id: &str) -> Option<&Port> {
        self.outputs.iter().find(|p| p.id == id)
    }
}

/// Every node implementation shares this contract. The engine never needs to
/// know about concrete node types.
#[async_trait]
pub trait NodeExecutor: Send + Sync {
    async fn execute(&self, ctx: &ExecutionContext, input: NodeInput) -> Result<NodeOutput>;
}

#[derive(Clone)]
struct RegisteredNode {
    definition: NodeDefinition,
    executor: Arc<dyn NodeExecutor>,
}

/// Registry of available node types.
#[derive(Default, Clone)]
pub struct NodeRegistry {
    nodes: HashMap<String, RegisteredNode>,
}

impl NodeRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registry pre-populated with all built-in node types.
    pub fn with_builtins() -> Self {
        let mut registry = Self::new();
        crate::nodes::register_builtins(&mut registry);
        registry
    }

    pub fn register(&mut self, definition: NodeDefinition, executor: Arc<dyn NodeExecutor>) {
        self.nodes.insert(
            definition.type_id.clone(),
            RegisteredNode {
                definition,
                executor,
            },
        );
    }

    pub fn has(&self, type_id: &str) -> bool {
        self.nodes.contains_key(type_id)
    }

    pub fn definition(&self, type_id: &str) -> Option<&NodeDefinition> {
        self.nodes.get(type_id).map(|n| &n.definition)
    }

    pub fn executor(&self, type_id: &str) -> Option<Arc<dyn NodeExecutor>> {
        self.nodes.get(type_id).map(|n| n.executor.clone())
    }

    pub fn definitions(&self) -> Vec<&NodeDefinition> {
        let mut defs: Vec<&NodeDefinition> = self.nodes.values().map(|n| &n.definition).collect();
        defs.sort_by(|a, b| {
            a.category_name()
                .cmp(&b.category_name())
                .then(a.name.cmp(&b.name))
        });
        defs
    }

    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }
}

impl NodeDefinition {
    fn category_name(&self) -> String {
        format!("{:?}", self.category)
    }
}
