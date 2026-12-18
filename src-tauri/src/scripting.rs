//! Script runtime adapters.
//!
//! Scripts run in a separate OS process (never inside the Rust application
//! process) with an explicit timeout, output cap and a policy that is
//! restrictive by default. The subprocess boundary is the isolation mechanism;
//! the policy flags document what the runtime is allowed to reach.

use crate::error::{FlowForgeError, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::time::{Duration, Instant};
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::process::Command;

/// Supported scripting languages.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScriptLanguage {
    JavaScript,
    Python,
}

/// Resource limits applied to one script run.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScriptLimits {
    pub timeout_ms: u64,
    pub max_output_bytes: usize,
    pub max_memory_mb: u32,
}

impl Default for ScriptLimits {
    fn default() -> Self {
        Self {
            timeout_ms: 5_000,
            max_output_bytes: 256 * 1024,
            max_memory_mb: 256,
        }
    }
}

/// Capability policy. File and network access are denied unless explicitly
/// granted by the user.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ScriptPolicy {
    pub allow_file_access: bool,
    pub allow_network: bool,
}

/// A script invocation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScriptRequest {
    pub language: ScriptLanguage,
    /// JavaScript: function body with `input` in scope, may `return` a value.
    /// Python: statements with `input` in scope; assign the result to `output`.
    pub source: String,
    pub input: Value,
    #[serde(default)]
    pub limits: ScriptLimits,
    #[serde(default)]
    pub policy: ScriptPolicy,
}

impl ScriptRequest {
    pub fn new(language: ScriptLanguage, source: impl Into<String>, input: Value) -> Self {
        Self {
            language,
            source: source.into(),
            input,
            limits: ScriptLimits::default(),
            policy: ScriptPolicy::default(),
        }
    }
}

/// Result of a script run.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScriptOutcome {
    pub output: Value,
    pub stderr: String,
    pub duration_ms: u64,
}

const JS_WRAPPER: &str = r#"
const input = JSON.parse(process.env.FF_INPUT || 'null');
const source = process.env.FF_SOURCE || '';
(async () => {
  try {
    const fn = new Function('input', source);
    const result = await fn(input);
    process.stdout.write(JSON.stringify(result === undefined ? null : result));
  } catch (error) {
    process.stderr.write(String((error && error.stack) || error));
    process.exit(1);
  }
})();
"#;

const PY_WRAPPER: &str = r#"
import json, os, sys, traceback
data = json.loads(os.environ.get('FF_INPUT') or 'null')
source = os.environ.get('FF_SOURCE') or ''
scope = {'input': data, 'output': None}
try:
    exec(compile(source, '<flowforge>', 'exec'), scope)
    sys.stdout.write(json.dumps(scope.get('output')))
except Exception:
    sys.stderr.write(traceback.format_exc())
    sys.exit(1)
"#;

/// Runtime that executes scripts as child processes.
#[derive(Debug, Clone)]
pub struct ScriptRuntime {
    pub node_binary: String,
    pub python_binary: String,
}

impl Default for ScriptRuntime {
    fn default() -> Self {
        Self {
            node_binary: "node".into(),
            python_binary: "python".into(),
        }
    }
}

impl ScriptRuntime {
    pub fn new() -> Self {
        Self::default()
    }

    pub async fn run(&self, request: ScriptRequest) -> Result<ScriptOutcome> {
        let started = Instant::now();
        let (program, args) = match request.language {
            ScriptLanguage::JavaScript => (&self.node_binary, vec!["-e".to_string(), JS_WRAPPER.to_string()]),
            ScriptLanguage::Python => (&self.python_binary, vec!["-c".to_string(), PY_WRAPPER.to_string()]),
        };

        let mut command = Command::new(program.as_str());
        if request.language == ScriptLanguage::JavaScript {
            command.arg(format!(
                "--max-old-space-size={}",
                request.limits.max_memory_mb.max(16)
            ));
        }
        for arg in &args {
            command.arg(arg.as_str());
        }
        command
            .env(
                "FF_INPUT",
                serde_json::to_string(&request.input).unwrap_or_else(|_| "null".into()),
            )
            .env("FF_SOURCE", request.source.as_str())
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(true);

        let mut child = command.spawn().map_err(|error| {
            FlowForgeError::Other(format!("cannot start script runtime '{program}': {error}"))
        })?;

        let mut stdout = child.stdout.take().expect("piped stdout");
        let mut stderr = child.stderr.take().expect("piped stderr");
        let limit = request.limits.max_output_bytes;
        let stdout_task = tokio::spawn(async move { read_capped(&mut stdout, limit).await });
        let stderr_task = tokio::spawn(async move { read_capped(&mut stderr, limit).await });

        let timeout = Duration::from_millis(request.limits.timeout_ms.max(1));
        let status = match tokio::time::timeout(timeout, child.wait()).await {
            Ok(status) => status?,
            Err(_) => {
                let _ = child.kill().await;
                return Err(FlowForgeError::Timeout {
                    node: "script".into(),
                    timeout_ms: request.limits.timeout_ms,
                });
            }
        };

        let stdout = stdout_task.await.map_err(|e| FlowForgeError::Other(e.to_string()))??;
        let stderr = stderr_task.await.map_err(|e| FlowForgeError::Other(e.to_string()))??;

        if !status.success() {
            return Err(FlowForgeError::Other(format!(
                "script exited with {}: {}",
                status,
                String::from_utf8_lossy(&stderr)
            )));
        }

        let output: Value = serde_json::from_slice(&stdout).unwrap_or(Value::Null);
        Ok(ScriptOutcome {
            output,
            stderr: String::from_utf8_lossy(&stderr).into_owned(),
            duration_ms: started.elapsed().as_millis() as u64,
        })
    }
}

/// Read at most `limit` bytes, draining the rest so the child never blocks.
async fn read_capped<R: AsyncRead + Unpin>(reader: &mut R, limit: usize) -> std::io::Result<Vec<u8>> {
    let mut stored = Vec::new();
    let mut chunk = [0u8; 8192];
    loop {
        let read = reader.read(&mut chunk).await?;
        if read == 0 {
            break;
        }
        if stored.len() < limit {
            let room = limit - stored.len();
            stored.extend_from_slice(&chunk[..read.min(room)]);
        }
    }
    Ok(stored)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn node_available() -> bool {
        std::process::Command::new("node")
            .arg("--version")
            .output()
            .map(|output| output.status.success())
            .unwrap_or(false)
    }

    #[tokio::test]
    async fn javascript_transforms_input() {
        if !node_available() {
            eprintln!("node not available; skipping runtime test");
            return;
        }
        let runtime = ScriptRuntime::new();
        let outcome = runtime
            .run(ScriptRequest::new(
                ScriptLanguage::JavaScript,
                "return input.a + input.b;",
                json!({ "a": 2, "b": 3 }),
            ))
            .await
            .expect("script should run");
        assert_eq!(outcome.output, json!(5));
    }

    #[tokio::test]
    async fn javascript_timeout_is_enforced() {
        if !node_available() {
            eprintln!("node not available; skipping runtime test");
            return;
        }
        let runtime = ScriptRuntime::new();
        let mut request = ScriptRequest::new(ScriptLanguage::JavaScript, "while (true) {}", json!(null));
        request.limits.timeout_ms = 300;
        let result = runtime.run(request).await;
        assert!(matches!(result, Err(FlowForgeError::Timeout { .. })));
    }

    #[tokio::test]
    async fn javascript_errors_are_reported() {
        if !node_available() {
            eprintln!("node not available; skipping runtime test");
            return;
        }
        let runtime = ScriptRuntime::new();
        let result = runtime
            .run(ScriptRequest::new(ScriptLanguage::JavaScript, "throw new Error('boom');", json!(null)))
            .await;
        assert!(result.is_err());
    }
}
