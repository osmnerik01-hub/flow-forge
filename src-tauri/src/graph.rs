//! Graph validation, cycle detection and topological ordering.

use crate::domain::Workflow;
use crate::error::{FlowForgeError, Result};
use crate::registry::NodeRegistry;
use serde::Serialize;
use std::collections::{HashMap, HashSet, VecDeque};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Error,
    Warning,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct ValidationIssue {
    pub severity: Severity,
    pub code: String,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub node_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub edge_id: Option<String>,
}

impl ValidationIssue {
    fn error(code: &str, message: impl Into<String>) -> Self {
        Self {
            severity: Severity::Error,
            code: code.into(),
            message: message.into(),
            node_id: None,
            edge_id: None,
        }
    }

    fn warning(code: &str, message: impl Into<String>) -> Self {
        Self {
            severity: Severity::Warning,
            code: code.into(),
            message: message.into(),
            node_id: None,
            edge_id: None,
        }
    }

    fn at_node(mut self, node: &str) -> Self {
        self.node_id = Some(node.to_string());
        self
    }

    fn at_edge(mut self, edge: &str) -> Self {
        self.edge_id = Some(edge.to_string());
        self
    }
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct ValidationReport {
    pub issues: Vec<ValidationIssue>,
}

impl ValidationReport {
    pub fn is_valid(&self) -> bool {
        !self.issues.iter().any(|i| i.severity == Severity::Error)
    }

    pub fn errors(&self) -> impl Iterator<Item = &ValidationIssue> {
        self.issues.iter().filter(|i| i.severity == Severity::Error)
    }

    pub fn warnings(&self) -> impl Iterator<Item = &ValidationIssue> {
        self.issues
            .iter()
            .filter(|i| i.severity == Severity::Warning)
    }

    fn push(&mut self, issue: ValidationIssue) {
        self.issues.push(issue);
    }
}

/// Validate the workflow both structurally and against the node registry.
pub fn validate(workflow: &Workflow, registry: &NodeRegistry) -> ValidationReport {
    let mut report = ValidationReport::default();

    if workflow.schema_version > crate::domain::WORKFLOW_SCHEMA_VERSION {
        report.push(ValidationIssue::error(
            "schema_version",
            format!(
                "unsupported schema version {} (max {})",
                workflow.schema_version,
                crate::domain::WORKFLOW_SCHEMA_VERSION
            ),
        ));
    }

    // Duplicate node ids.
    let mut seen_nodes = HashSet::new();
    for node in &workflow.nodes {
        if !seen_nodes.insert(node.id.clone()) {
            report.push(
                ValidationIssue::error(
                    "duplicate_node",
                    format!("duplicate node id '{}'", node.id),
                )
                .at_node(&node.id),
            );
        }
        match registry.definition(&node.node_type) {
            None => report.push(
                ValidationIssue::error(
                    "unknown_node_type",
                    format!("unknown node type '{}'", node.node_type),
                )
                .at_node(&node.id),
            ),
            Some(def) => {
                if let Some(err) = validate_config(def, node) {
                    report.push(err.at_node(&node.id));
                }
            }
        }
    }

    // Edge checks.
    let mut seen_edges = HashSet::new();
    let mut connected_inputs: HashMap<String, HashSet<String>> = HashMap::new();
    for edge in &workflow.edges {
        if !seen_edges.insert(edge.id.clone()) {
            report.push(
                ValidationIssue::error(
                    "duplicate_edge",
                    format!("duplicate edge id '{}'", edge.id),
                )
                .at_edge(&edge.id),
            );
        }
        if edge.source == edge.target {
            report.push(
                ValidationIssue::error("self_loop", "an edge cannot connect a node to itself")
                    .at_edge(&edge.id),
            );
        }
        let source = workflow.node(&edge.source);
        let target = workflow.node(&edge.target);
        if source.is_none() {
            report.push(
                ValidationIssue::error(
                    "missing_source",
                    format!("edge source '{}' does not exist", edge.source),
                )
                .at_edge(&edge.id),
            );
        }
        if target.is_none() {
            report.push(
                ValidationIssue::error(
                    "missing_target",
                    format!("edge target '{}' does not exist", edge.target),
                )
                .at_edge(&edge.id),
            );
        }
        if let (Some(source), Some(target)) = (source, target) {
            let source_def = registry.definition(&source.node_type);
            let target_def = registry.definition(&target.node_type);
            match source_def.and_then(|d| d.output(&edge.source_port)) {
                None => report.push(
                    ValidationIssue::error(
                        "invalid_source_port",
                        format!(
                            "node '{}' has no output port '{}'",
                            source.id, edge.source_port
                        ),
                    )
                    .at_edge(&edge.id),
                ),
                Some(port) => {
                    if let Some(target_port) = target_def.and_then(|d| d.input(&edge.target_port)) {
                        if !port.data_type.accepts(target_port.data_type) {
                            report.push(
                                ValidationIssue::error(
                                    "type_mismatch",
                                    format!(
                                        "cannot connect {:?} output '{}' to {:?} input '{}'",
                                        port.data_type,
                                        port.id,
                                        target_port.data_type,
                                        target_port.id
                                    ),
                                )
                                .at_edge(&edge.id),
                            );
                        }
                    }
                }
            }
            if target_def
                .and_then(|d| d.input(&edge.target_port))
                .is_none()
            {
                report.push(
                    ValidationIssue::error(
                        "invalid_target_port",
                        format!(
                            "node '{}' has no input port '{}'",
                            target.id, edge.target_port
                        ),
                    )
                    .at_edge(&edge.id),
                );
            }
            connected_inputs
                .entry(target.id.clone())
                .or_default()
                .insert(edge.target_port.clone());
        }
    }

    // Missing required inputs.
    for node in &workflow.nodes {
        if let Some(def) = registry.definition(&node.node_type) {
            let connected = connected_inputs.get(&node.id);
            for port in def.inputs.iter().filter(|p| p.required) {
                if !connected.map(|c| c.contains(&port.id)).unwrap_or(false) {
                    report.push(
                        ValidationIssue::warning(
                            "missing_input",
                            format!(
                                "required input '{}' of node '{}' is not connected",
                                port.id,
                                node.label_or_id()
                            ),
                        )
                        .at_node(&node.id),
                    );
                }
            }
        }
    }

    // Cycles.
    if let Err(cycle) = topological_order(workflow) {
        report.push(ValidationIssue::error("cycle", cycle.to_string()));
    }

    // Unreachable nodes (not connected to anything) as warnings.
    if workflow.nodes.len() > 1 {
        let mut connected: HashSet<&str> = HashSet::new();
        for edge in &workflow.edges {
            connected.insert(edge.source.as_str());
            connected.insert(edge.target.as_str());
        }
        for node in &workflow.nodes {
            if !connected.contains(node.id.as_str()) {
                report.push(
                    ValidationIssue::warning(
                        "isolated_node",
                        format!("node '{}' is not connected", node.label_or_id()),
                    )
                    .at_node(&node.id),
                );
            }
        }
    }

    report
}

fn validate_config(
    def: &crate::registry::NodeDefinition,
    node: &crate::domain::NodeInstance,
) -> Option<ValidationIssue> {
    let required = def.config_schema.get("required").and_then(|r| r.as_array());
    if let Some(required) = required {
        for key in required.iter().filter_map(|k| k.as_str()) {
            if node.config.get(key).is_none() {
                return Some(ValidationIssue::error(
                    "missing_config",
                    format!(
                        "node '{}' is missing required config '{}'",
                        node.label_or_id(),
                        key
                    ),
                ));
            }
        }
    }
    None
}

impl crate::domain::NodeInstance {
    pub fn label_or_id(&self) -> &str {
        if self.label.is_empty() {
            &self.id
        } else {
            &self.label
        }
    }
}

/// Kahn topological sort. Returns node ids in dependency order.
pub fn topological_order(workflow: &Workflow) -> Result<Vec<String>> {
    let mut indegree: HashMap<&str, usize> =
        workflow.nodes.iter().map(|n| (n.id.as_str(), 0)).collect();
    let mut adjacency: HashMap<&str, Vec<&str>> = HashMap::new();
    for edge in &workflow.edges {
        if edge.source == edge.target {
            continue;
        }
        if indegree.contains_key(edge.target.as_str())
            && indegree.contains_key(edge.source.as_str())
        {
            *indegree.get_mut(edge.target.as_str()).unwrap() += 1;
            adjacency
                .entry(edge.source.as_str())
                .or_default()
                .push(edge.target.as_str());
        }
    }

    let mut queue: VecDeque<&str> = indegree
        .iter()
        .filter(|(_, d)| **d == 0)
        .map(|(id, _)| *id)
        .collect();
    // Deterministic order.
    let mut sorted_queue: Vec<&str> = queue.drain(..).collect();
    sorted_queue.sort();
    queue.extend(sorted_queue);

    let mut order = Vec::with_capacity(workflow.nodes.len());
    while let Some(node) = queue.pop_front() {
        order.push(node.to_string());
        if let Some(next) = adjacency.get(node) {
            let mut ready = Vec::new();
            for target in next {
                let degree = indegree.get_mut(target).unwrap();
                *degree -= 1;
                if *degree == 0 {
                    ready.push(*target);
                }
            }
            ready.sort();
            queue.extend(ready);
        }
    }

    if order.len() != workflow.nodes.len() {
        let remaining: Vec<&str> = indegree
            .iter()
            .filter(|(_, d)| **d > 0)
            .map(|(id, _)| *id)
            .collect();
        return Err(FlowForgeError::Validation(format!(
            "workflow contains a cycle involving: {}",
            remaining.join(", ")
        )));
    }
    Ok(order)
}

/// Group nodes into topological levels. Nodes in the same level are
/// independent and may run concurrently.
pub fn topological_levels(workflow: &Workflow) -> Result<Vec<Vec<String>>> {
    let order = topological_order(workflow)?;
    let mut level_of: HashMap<&str, usize> = HashMap::new();
    for id in &order {
        let mut level = 0;
        for edge in workflow.edges.iter().filter(|e| e.target == *id) {
            if let Some(source_level) = level_of.get(edge.source.as_str()) {
                level = level.max(*source_level + 1);
            }
        }
        level_of.insert(id.as_str(), level);
    }
    let mut levels: Vec<Vec<String>> = Vec::new();
    for id in &order {
        let level = level_of[id.as_str()];
        if levels.len() <= level {
            levels.resize(level + 1, Vec::new());
        }
        levels[level].push(id.clone());
    }
    Ok(levels)
}
