//! SQLite persistence for workflows and execution history using SQLx.

use crate::context::ExecutionResult;
use crate::domain::Workflow;
use crate::error::{FlowForgeError, Result};
use serde::{Deserialize, Serialize};
use sqlx::sqlite::{SqlitePool, SqlitePoolOptions};
use sqlx::Row;

/// Lightweight workflow list entry.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkflowSummary {
    pub id: String,
    pub name: String,
    pub description: String,
    pub node_count: usize,
    pub updated_at: String,
}

/// Lightweight execution history entry.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExecutionSummary {
    pub execution_id: String,
    pub workflow_id: String,
    pub state: String,
    pub duration_ms: i64,
    pub started_at: String,
}

/// Repository backed by a SQLite connection pool.
#[derive(Clone)]
pub struct WorkflowRepository {
    pool: SqlitePool,
}

impl WorkflowRepository {
    /// Connect to a SQLite database and run migrations.
    pub async fn connect(url: &str) -> Result<Self> {
        let pool = SqlitePoolOptions::new()
            .max_connections(if url.contains(":memory:") { 1 } else { 5 })
            .connect(url)
            .await
            .map_err(|e| FlowForgeError::Database(e.to_string()))?;
        let repo = Self { pool };
        repo.migrate().await?;
        Ok(repo)
    }

    /// In-memory repository, useful for tests.
    pub async fn in_memory() -> Result<Self> {
        Self::connect("sqlite::memory:").await
    }

    pub fn pool(&self) -> &SqlitePool {
        &self.pool
    }

    async fn migrate(&self) -> Result<()> {
        sqlx::query(
            "CREATE TABLE IF NOT EXISTS workflows (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                description TEXT NOT NULL DEFAULT '',
                document TEXT NOT NULL,
                node_count INTEGER NOT NULL DEFAULT 0,
                updated_at TEXT NOT NULL
            )",
        )
        .execute(&self.pool)
        .await?;
        sqlx::query(
            "CREATE TABLE IF NOT EXISTS executions (
                execution_id TEXT PRIMARY KEY,
                workflow_id TEXT NOT NULL,
                state TEXT NOT NULL,
                duration_ms INTEGER NOT NULL,
                started_at TEXT NOT NULL,
                finished_at TEXT NOT NULL,
                document TEXT NOT NULL
            )",
        )
        .execute(&self.pool)
        .await?;
        sqlx::query(
            "CREATE INDEX IF NOT EXISTS idx_executions_workflow ON executions(workflow_id)",
        )
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Insert or update a workflow document.
    pub async fn save(&self, workflow: &Workflow) -> Result<()> {
        let document = serde_json::to_string(workflow)?;
        let updated_at = chrono::Utc::now().to_rfc3339();
        sqlx::query(
            "INSERT INTO workflows (id, name, description, document, node_count, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(id) DO UPDATE SET
                name = excluded.name,
                description = excluded.description,
                document = excluded.document,
                node_count = excluded.node_count,
                updated_at = excluded.updated_at",
        )
        .bind(workflow.id.as_str())
        .bind(workflow.name.as_str())
        .bind(workflow.description.as_str())
        .bind(document)
        .bind(workflow.nodes.len() as i64)
        .bind(updated_at)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Load a workflow by id.
    pub async fn get(&self, id: &str) -> Result<Option<Workflow>> {
        let row = sqlx::query("SELECT document FROM workflows WHERE id = ?1")
            .bind(id)
            .fetch_optional(&self.pool)
            .await?;
        match row {
            Some(row) => {
                let document: String = row.try_get("document")?;
                Ok(Some(serde_json::from_str(&document)?))
            }
            None => Ok(None),
        }
    }

    /// List all workflows.
    pub async fn list(&self) -> Result<Vec<WorkflowSummary>> {
        let rows = sqlx::query(
            "SELECT id, name, description, node_count, updated_at FROM workflows ORDER BY updated_at DESC",
        )
        .fetch_all(&self.pool)
        .await?;
        rows.into_iter()
            .map(|row| {
                Ok(WorkflowSummary {
                    id: row.try_get("id")?,
                    name: row.try_get("name")?,
                    description: row.try_get("description")?,
                    node_count: row.try_get::<i64, _>("node_count")? as usize,
                    updated_at: row.try_get("updated_at")?,
                })
            })
            .collect()
    }

    /// Delete a workflow. Returns true when a row was removed.
    pub async fn delete(&self, id: &str) -> Result<bool> {
        let result = sqlx::query("DELETE FROM workflows WHERE id = ?1")
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(result.rows_affected() > 0)
    }

    /// Persist an execution result into history.
    pub async fn save_execution(&self, result: &ExecutionResult) -> Result<()> {
        let document = serde_json::to_string(result)?;
        let state = format!("{:?}", result.state).to_lowercase();
        sqlx::query(
            "INSERT OR REPLACE INTO executions
                (execution_id, workflow_id, state, duration_ms, started_at, finished_at, document)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        )
        .bind(result.execution_id.as_str())
        .bind(result.workflow_id.as_str())
        .bind(state.as_str())
        .bind(result.duration_ms as i64)
        .bind(result.started_at.as_str())
        .bind(result.finished_at.as_str())
        .bind(document)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Execution history, optionally filtered by workflow.
    pub async fn list_executions(
        &self,
        workflow_id: Option<&str>,
    ) -> Result<Vec<ExecutionSummary>> {
        let rows = match workflow_id {
            Some(id) => {
                sqlx::query(
                    "SELECT execution_id, workflow_id, state, duration_ms, started_at FROM executions WHERE workflow_id = ?1 ORDER BY started_at DESC",
                )
                .bind(id)
                .fetch_all(&self.pool)
                .await?
            }
            None => {
                sqlx::query(
                    "SELECT execution_id, workflow_id, state, duration_ms, started_at FROM executions ORDER BY started_at DESC",
                )
                .fetch_all(&self.pool)
                .await?
            }
        };
        rows.into_iter()
            .map(|row| {
                Ok(ExecutionSummary {
                    execution_id: row.try_get("execution_id")?,
                    workflow_id: row.try_get("workflow_id")?,
                    state: row.try_get("state")?,
                    duration_ms: row.try_get("duration_ms")?,
                    started_at: row.try_get("started_at")?,
                })
            })
            .collect()
    }

    /// Load a full execution document.
    pub async fn get_execution(&self, execution_id: &str) -> Result<Option<ExecutionResult>> {
        let row = sqlx::query("SELECT document FROM executions WHERE execution_id = ?1")
            .bind(execution_id)
            .fetch_optional(&self.pool)
            .await?;
        match row {
            Some(row) => {
                let document: String = row.try_get("document")?;
                Ok(Some(serde_json::from_str(&document)?))
            }
            None => Ok(None),
        }
    }
}
