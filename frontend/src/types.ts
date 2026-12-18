export type DataType = 'any' | 'json' | 'string' | 'number' | 'boolean' | 'object' | 'array';

export interface Port {
  id: string;
  name: string;
  kind: 'input' | 'output';
  dataType: DataType;
  required?: boolean;
}

export type NodeCategory =
  | 'trigger'
  | 'file'
  | 'data'
  | 'logic'
  | 'http'
  | 'utility'
  | 'database'
  | 'script'
  | 'plugin';

export interface ConfigField {
  key: string;
  label: string;
  type: 'text' | 'number' | 'json' | 'select' | 'boolean' | 'code';
  placeholder?: string;
  options?: string[];
}

export interface NodeDefinition {
  typeId: string;
  name: string;
  description: string;
  category: NodeCategory;
  version: number;
  inputs: Port[];
  outputs: Port[];
  configSchema: { required?: string[]; fields?: ConfigField[] };
  example: Record<string, unknown>;
}

export interface Position {
  x: number;
  y: number;
}

export interface NodeInstance {
  id: string;
  nodeType: string;
  label: string;
  config: Record<string, unknown>;
  position: Position;
}

export interface Edge {
  id: string;
  source: string;
  sourcePort: string;
  target: string;
  targetPort: string;
}

export interface Workflow {
  id: string;
  name: string;
  description: string;
  schemaVersion: number;
  nodes: NodeInstance[];
  edges: Edge[];
  metadata: { tags: string[]; createdAt: string; updatedAt: string };
}

export type NodeStatus =
  | 'pending'
  | 'running'
  | 'succeeded'
  | 'failed'
  | 'skipped'
  | 'cancelled';

export interface NodeRecord {
  nodeId: string;
  status: NodeStatus;
  startedAt?: string;
  finishedAt?: string;
  durationMs: number;
  attempts: number;
  outputs: Record<string, unknown>;
  error?: string;
}

export type ExecutionState = 'queued' | 'running' | 'succeeded' | 'failed' | 'cancelled';

export interface LogEntry {
  time: string;
  level: 'debug' | 'info' | 'warn' | 'error';
  nodeId?: string;
  message: string;
}

export interface ExecutionResult {
  id: string;
  workflowId: string;
  workflowName: string;
  state: ExecutionState;
  startedAt: string;
  finishedAt: string;
  durationMs: number;
  nodes: NodeRecord[];
  logs: LogEntry[];
  error?: string;
}

export interface ValidationIssue {
  severity: 'error' | 'warning';
  code: string;
  message: string;
  nodeId?: string;
  edgeId?: string;
}

export interface Settings {
  theme: 'dark' | 'light';
  autosave: boolean;
  maxConcurrency: number;
  nodeTimeoutMs: number;
  workspace: string;
}

export interface ExecutionEvent {
  kind: 'node-start' | 'node-finish' | 'log' | 'workflow-finish';
  nodeId?: string;
  status?: NodeStatus;
  message?: string;
  record?: NodeRecord;
  state?: ExecutionState;
}
