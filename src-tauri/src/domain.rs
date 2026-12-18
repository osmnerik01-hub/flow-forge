//! Domain model for workflows.
//!
//! The domain model is intentionally independent from the canvas/UI state. It
//! only carries an optional presentation hint (`position`) so that saved
//! workflows can restore their layout; the execution engine ignores it.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Current workflow schema version understood by this build.
pub const WORKFLOW_SCHEMA_VERSION: u32 = 1;

pub type NodeId = String;
pub type EdgeId = String;

/// Supported data types flowing between ports.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum DataType {
    #[default]
    Any,
    Json,
    String,
    Number,
    Boolean,
    Object,
    Array,
}

impl DataType {
    /// Whether a value produced as `self` may be consumed by `expected`.
    pub fn accepts(self, expected: DataType) -> bool {
        matches!((self, expected), (_, DataType::Any) | (DataType::Any, _))
            || self == expected
            || matches!((self, expected), (DataType::Object, DataType::Json))
            || matches!((self, expected), (DataType::Array, DataType::Json))
    }
}

/// Port direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PortKind {
    Input,
    Output,
}

/// A typed input or output port declared by a node type.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Port {
    pub id: String,
    pub name: String,
    pub kind: PortKind,
    #[serde(default)]
    pub data_type: DataType,
    #[serde(default = "default_true")]
    pub required: bool,
}

fn default_true() -> bool {
    true
}

impl Port {
    pub fn input(id: &str, name: &str, data_type: DataType) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            kind: PortKind::Input,
            data_type,
            required: true,
        }
    }

    pub fn output(id: &str, name: &str, data_type: DataType) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            kind: PortKind::Output,
            data_type,
            required: false,
        }
    }
}

/// Canvas position hint. Not used by the engine.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
pub struct Position {
    pub x: f64,
    pub y: f64,
}

/// A configured node instance inside a workflow.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct NodeInstance {
    pub id: NodeId,
    /// Node type identifier, e.g. `"logic.if"`.
    pub node_type: String,
    #[serde(default)]
    pub label: String,
    /// Node configuration. Shape validated against the node definition schema.
    #[serde(default)]
    pub config: serde_json::Value,
    /// Presentation hint only; ignored by the engine.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<Position>,
}

/// A directed connection between an output port and an input port.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Edge {
    pub id: EdgeId,
    pub source: NodeId,
    pub source_port: String,
    pub target: NodeId,
    pub target_port: String,
}

/// Metadata about a workflow document.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct WorkflowMetadata {
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub created_at: Option<String>,
    #[serde(default)]
    pub updated_at: Option<String>,
    /// Version history entries (newest last).
    #[serde(default)]
    pub versions: Vec<WorkflowVersion>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct WorkflowVersion {
    pub version: u32,
    pub saved_at: String,
    #[serde(default)]
    pub note: String,
}

/// The versioned, serialisable workflow document.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Workflow {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    #[serde(default)]
    pub nodes: Vec<NodeInstance>,
    #[serde(default)]
    pub edges: Vec<Edge>,
    #[serde(default)]
    pub metadata: WorkflowMetadata,
}

fn default_schema_version() -> u32 {
    WORKFLOW_SCHEMA_VERSION
}

impl Workflow {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            name: name.into(),
            description: String::new(),
            schema_version: WORKFLOW_SCHEMA_VERSION,
            nodes: Vec::new(),
            edges: Vec::new(),
            metadata: WorkflowMetadata::default(),
        }
    }

    pub fn node(&self, id: &str) -> Option<&NodeInstance> {
        self.nodes.iter().find(|n| n.id == id)
    }

    /// Incoming edges grouped by target node.
    pub fn incoming(&self) -> HashMap<&str, Vec<&Edge>> {
        let mut map: HashMap<&str, Vec<&Edge>> = HashMap::new();
        for edge in &self.edges {
            map.entry(edge.target.as_str()).or_default().push(edge);
        }
        map
    }

    pub fn outgoing(&self) -> HashMap<&str, Vec<&Edge>> {
        let mut map: HashMap<&str, Vec<&Edge>> = HashMap::new();
        for edge in &self.edges {
            map.entry(edge.source.as_str()).or_default().push(edge);
        }
        map
    }

    /// Validate the schema version is understood.
    pub fn check_schema_version(&self) -> crate::error::Result<()> {
        if self.schema_version > WORKFLOW_SCHEMA_VERSION {
            return Err(crate::error::FlowForgeError::Validation(format!(
                "unsupported workflow schema version {} (this build supports up to {})",
                self.schema_version, WORKFLOW_SCHEMA_VERSION
            )));
        }
        Ok(())
    }
}
