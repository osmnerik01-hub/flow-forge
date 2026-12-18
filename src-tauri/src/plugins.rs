//! Plugin architecture: manifest format, discovery, compatibility checks and
//! enable/disable management.
//!
//! A plugin is a directory containing a `plugin.json` manifest. Discovery is
//! explicit (the caller passes the plugin directory) and plugins are never
//! enabled automatically: an incompatible or disabled plugin keeps its data and
//! is simply not loaded.

use crate::error::{FlowForgeError, Result};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// Plugin API version understood by this build.
pub const PLUGIN_API_VERSION: u32 = 1;

/// Manifest file name inside a plugin directory.
pub const MANIFEST_FILE: &str = "plugin.json";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PluginManifest {
    pub id: String,
    pub name: String,
    pub version: String,
    pub api_version: u32,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub author: String,
    /// Node types contributed by this plugin.
    #[serde(default)]
    pub nodes: Vec<PluginNodeDeclaration>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PluginNodeDeclaration {
    pub type_id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    /// JavaScript handler file (relative to the plugin directory) executed in
    /// the script subprocess when this node runs.
    #[serde(default)]
    pub handler: Option<String>,
}

impl PluginManifest {
    /// A plugin is compatible when it targets the API generation this build
    /// implements.
    pub fn is_compatible(&self) -> bool {
        self.api_version == PLUGIN_API_VERSION
    }

    /// Validate required manifest fields.
    pub fn validate(&self) -> Result<()> {
        if self.id.trim().is_empty() {
            return Err(FlowForgeError::Validation("plugin id is empty".into()));
        }
        if self.version.trim().is_empty() {
            return Err(FlowForgeError::Validation(format!(
                "plugin '{}' has no version",
                self.id
            )));
        }
        for node in &self.nodes {
            if node.type_id.trim().is_empty() {
                return Err(FlowForgeError::Validation(format!(
                    "plugin '{}' declares a node without a type id",
                    self.id
                )));
            }
        }
        Ok(())
    }
}

/// A plugin found on disk.
#[derive(Debug, Clone)]
pub struct DiscoveredPlugin {
    pub manifest: PluginManifest,
    pub directory: PathBuf,
}

/// Discovery outcome: usable plugins plus per-directory problems.
#[derive(Debug, Default, Clone)]
pub struct DiscoveryReport {
    pub plugins: Vec<DiscoveredPlugin>,
    pub problems: Vec<String>,
}

/// Manages the set of known plugins and which ones are enabled.
#[derive(Debug, Default, Clone)]
pub struct PluginManager {
    plugins: HashMap<String, DiscoveredPlugin>,
    enabled: HashSet<String>,
}

impl PluginManager {
    pub fn new() -> Self {
        Self::default()
    }

    /// Scan `directory` for plugin subdirectories containing a manifest.
    /// Invalid or duplicate plugins are reported, never silently ignored, and
    /// are not registered.
    pub fn discover(&mut self, directory: &Path) -> DiscoveryReport {
        let mut report = DiscoveryReport::default();
        let entries = match std::fs::read_dir(directory) {
            Ok(entries) => entries,
            Err(err) => {
                report.problems.push(format!(
                    "cannot read plugin directory '{}': {err}",
                    directory.display()
                ));
                return report;
            }
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let manifest_path = path.join(MANIFEST_FILE);
            if !manifest_path.exists() {
                continue;
            }
            match load_manifest(&manifest_path) {
                Ok(manifest) => {
                    if let Err(err) = manifest.validate() {
                        report.problems.push(format!("{}: {err}", manifest_path.display()));
                        continue;
                    }
                    if self.plugins.contains_key(&manifest.id) {
                        report
                            .problems
                            .push(format!("duplicate plugin id '{}' at {}", manifest.id, path.display()));
                        continue;
                    }
                    report.plugins.push(DiscoveredPlugin {
                        manifest: manifest.clone(),
                        directory: path.clone(),
                    });
                    self.plugins.insert(
                        manifest.id.clone(),
                        DiscoveredPlugin {
                            manifest,
                            directory: path,
                        },
                    );
                }
                Err(err) => report.problems.push(format!("{}: {err}", manifest_path.display())),
            }
        }
        report.plugins.sort_by(|a, b| a.manifest.id.cmp(&b.manifest.id));
        report
    }

    /// Enable a plugin only when it is known and compatible.
    pub fn enable(&mut self, id: &str) -> Result<()> {
        let plugin = self
            .plugins
            .get(id)
            .ok_or_else(|| FlowForgeError::Other(format!("unknown plugin '{id}'")))?;
        if !plugin.manifest.is_compatible() {
            return Err(FlowForgeError::Validation(format!(
                "plugin '{id}' targets API v{} but this build supports v{}",
                plugin.manifest.api_version, PLUGIN_API_VERSION
            )));
        }
        self.enabled.insert(id.to_string());
        Ok(())
    }

    pub fn disable(&mut self, id: &str) -> bool {
        self.enabled.remove(id)
    }

    pub fn is_enabled(&self, id: &str) -> bool {
        self.enabled.contains(id)
    }

    /// Manifests currently enabled, in stable order.
    pub fn enabled_plugins(&self) -> Vec<&DiscoveredPlugin> {
        let mut plugins: Vec<&DiscoveredPlugin> = self
            .plugins
            .iter()
            .filter(|(id, _)| self.enabled.contains(*id))
            .map(|(_, plugin)| plugin)
            .collect();
        plugins.sort_by(|a, b| a.manifest.id.cmp(&b.manifest.id));
        plugins
    }

    pub fn all_plugins(&self) -> Vec<&DiscoveredPlugin> {
        let mut plugins: Vec<&DiscoveredPlugin> = self.plugins.values().collect();
        plugins.sort_by(|a, b| a.manifest.id.cmp(&b.manifest.id));
        plugins
    }

    pub fn get(&self, id: &str) -> Option<&DiscoveredPlugin> {
        self.plugins.get(id)
    }
}

fn load_manifest(path: &Path) -> Result<PluginManifest> {
    let text = std::fs::read_to_string(path)?;
    let manifest: PluginManifest = serde_json::from_str(&text)?;
    Ok(manifest)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn create_plugin(root: &Path, id: &str, api_version: u32) -> PathBuf {
        let directory = root.join(id);
        std::fs::create_dir_all(&directory).unwrap();
        let manifest = PluginManifest {
            id: id.into(),
            name: format!("{id} plugin"),
            version: "0.1.0".into(),
            api_version,
            description: String::new(),
            author: String::new(),
            nodes: vec![PluginNodeDeclaration {
                type_id: format!("{id}.node"),
                name: "Node".into(),
                description: String::new(),
                handler: None,
            }],
        };
        std::fs::write(
            directory.join(MANIFEST_FILE),
            serde_json::to_string_pretty(&manifest).unwrap(),
        )
        .unwrap();
        directory
    }

    fn temp_root() -> PathBuf {
        let root = std::env::temp_dir().join(format!("ff-plugins-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        root
    }

    #[test]
    fn discovery_enable_and_disable() {
        let root = temp_root();
        create_plugin(&root, "demo.plugin", PLUGIN_API_VERSION);
        let mut manager = PluginManager::new();
        let report = manager.discover(&root);
        assert_eq!(report.plugins.len(), 1);
        assert!(report.problems.is_empty());

        manager.enable("demo.plugin").unwrap();
        assert!(manager.is_enabled("demo.plugin"));
        assert_eq!(manager.enabled_plugins().len(), 1);

        assert!(manager.disable("demo.plugin"));
        assert!(!manager.is_enabled("demo.plugin"));
        // Disabling never removes the plugin data/manifest.
        assert!(manager.get("demo.plugin").is_some());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn incompatible_plugin_is_refused() {
        let root = temp_root();
        create_plugin(&root, "future.plugin", PLUGIN_API_VERSION + 99);
        let mut manager = PluginManager::new();
        manager.discover(&root);
        assert!(manager.enable("future.plugin").is_err());
        assert!(!manager.is_enabled("future.plugin"));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn invalid_manifest_is_reported() {
        let root = temp_root();
        let directory = root.join("broken");
        std::fs::create_dir_all(&directory).unwrap();
        std::fs::write(directory.join(MANIFEST_FILE), "{ not json").unwrap();
        let mut manager = PluginManager::new();
        let report = manager.discover(&root);
        assert!(report.plugins.is_empty());
        assert_eq!(report.problems.len(), 1);
        let _ = std::fs::remove_dir_all(root);
    }
}

