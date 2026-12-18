import type {
  Edge,
  ExecutionEvent,
  ExecutionResult,
  LogEntry,
  NodeInstance,
  NodeRecord,
  NodeStatus,
  ValidationIssue,
  Workflow,
} from './types';
import { definitionFor } from './nodeLibrary';

// ---------------------------------------------------------------------------
// Validation
// ---------------------------------------------------------------------------

export function validateWorkflow(workflow: Workflow): ValidationIssue[] {
  const issues: ValidationIssue[] = [];
  const nodeIds = new Set<string>();
  const edgeIds = new Set<string>();

  if (workflow.schemaVersion > 1) {
    issues.push({
      severity: 'error',
      code: 'schema_version',
      message: `Unsupported schema version ${workflow.schemaVersion}`,
    });
  }

  for (const node of workflow.nodes) {
    if (nodeIds.has(node.id)) {
      issues.push({
        severity: 'error',
        code: 'duplicate_node',
        message: `Duplicate node id ${node.id}`,
        nodeId: node.id,
      });
    }
    nodeIds.add(node.id);
    const def = definitionFor(node.nodeType);
    if (!def) {
      issues.push({
        severity: 'error',
        code: 'unknown_node_type',
        message: `Unknown node type ${node.nodeType}`,
        nodeId: node.id,
      });
      continue;
    }
    for (const required of def.configSchema.required ?? []) {
      if (node.config[required] === undefined || node.config[required] === '') {
        issues.push({
          severity: 'error',
          code: 'missing_config',
          message: `${node.label} is missing required config "${required}"`,
          nodeId: node.id,
        });
      }
    }
  }

  const connectedInputs = new Map<string, Set<string>>();
  for (const edge of workflow.edges) {
    if (edgeIds.has(edge.id)) {
      issues.push({ severity: 'error', code: 'duplicate_edge', message: 'Duplicate edge id', edgeId: edge.id });
    }
    edgeIds.add(edge.id);
    const source = workflow.nodes.find((n) => n.id === edge.source);
    const target = workflow.nodes.find((n) => n.id === edge.target);
    if (!source || !target) {
      issues.push({
        severity: 'error',
        code: 'missing_endpoint',
        message: 'Edge references a node that does not exist',
        edgeId: edge.id,
      });
      continue;
    }
    if (edge.source === edge.target) {
      issues.push({ severity: 'error', code: 'self_loop', message: 'An edge cannot connect a node to itself', edgeId: edge.id });
    }
    const sourceDef = definitionFor(source.nodeType);
    const targetDef = definitionFor(target.nodeType);
    const sourcePort = sourceDef?.outputs.find((p) => p.id === edge.sourcePort);
    const targetPort = targetDef?.inputs.find((p) => p.id === edge.targetPort);
    if (!sourcePort) {
      issues.push({
        severity: 'error',
        code: 'invalid_source_port',
        message: `${source.label} has no output "${edge.sourcePort}"`,
        edgeId: edge.id,
      });
    }
    if (!targetPort) {
      issues.push({
        severity: 'error',
        code: 'invalid_target_port',
        message: `${target.label} has no input "${edge.targetPort}"`,
        edgeId: edge.id,
      });
    }
    if (sourcePort && targetPort && !typesCompatible(sourcePort.dataType, targetPort.dataType)) {
      issues.push({
        severity: 'error',
        code: 'type_mismatch',
        message: `Cannot connect ${sourcePort.dataType} output to ${targetPort.dataType} input`,
        edgeId: edge.id,
      });
    }
    if (targetPort) {
      const set = connectedInputs.get(target.id) ?? new Set<string>();
      set.add(targetPort.id);
      connectedInputs.set(target.id, set);
    }
  }

  for (const node of workflow.nodes) {
    const def = definitionFor(node.nodeType);
    if (!def) continue;
    for (const port of def.inputs.filter((p) => p.required)) {
      if (!connectedInputs.get(node.id)?.has(port.id)) {
        issues.push({
          severity: 'warning',
          code: 'missing_input',
          message: `Required input "${port.id}" of ${node.label} is not connected`,
          nodeId: node.id,
        });
      }
    }
  }

  if (detectCycle(workflow)) {
    issues.push({ severity: 'error', code: 'cycle', message: 'Workflow contains a cycle' });
  }

  if (workflow.nodes.length > 1) {
    const connected = new Set<string>();
    for (const edge of workflow.edges) {
      connected.add(edge.source);
      connected.add(edge.target);
    }
    for (const node of workflow.nodes) {
      if (!connected.has(node.id)) {
        issues.push({
          severity: 'warning',
          code: 'isolated_node',
          message: `${node.label} is not connected`,
          nodeId: node.id,
        });
      }
    }
  }

  return issues;
}

function typesCompatible(source: string, target: string): boolean {
  if (source === 'any' || target === 'any') return true;
  if (source === target) return true;
  if (target === 'json' && (source === 'object' || source === 'array')) return true;
  return false;
}

// ---------------------------------------------------------------------------
// Graph helpers
// ---------------------------------------------------------------------------

export function detectCycle(workflow: Workflow): boolean {
  const indegree = new Map<string, number>();
  const adjacency = new Map<string, string[]>();
  for (const node of workflow.nodes) indegree.set(node.id, 0);
  for (const edge of workflow.edges) {
    if (!indegree.has(edge.source) || !indegree.has(edge.target)) continue;
    indegree.set(edge.target, (indegree.get(edge.target) ?? 0) + 1);
    adjacency.set(edge.source, [...(adjacency.get(edge.source) ?? []), edge.target]);
  }
  const queue = [...indegree.entries()].filter(([, d]) => d === 0).map(([id]) => id);
  let visited = 0;
  while (queue.length) {
    const node = queue.shift()!;
    visited++;
    for (const next of adjacency.get(node) ?? []) {
      const degree = (indegree.get(next) ?? 1) - 1;
      indegree.set(next, degree);
      if (degree === 0) queue.push(next);
    }
  }
  return visited !== workflow.nodes.length;
}

export function topologicalLevels(workflow: Workflow): string[][] {
  const levelOf = new Map<string, number>();
  const order = topologicalOrder(workflow);
  for (const id of order) {
    let level = 0;
    for (const edge of workflow.edges.filter((e) => e.target === id)) {
      level = Math.max(level, (levelOf.get(edge.source) ?? 0) + 1);
    }
    levelOf.set(id, level);
  }
  const levels: string[][] = [];
  for (const id of order) {
    const level = levelOf.get(id) ?? 0;
    (levels[level] ??= []).push(id);
  }
  return levels;
}

export function topologicalOrder(workflow: Workflow): string[] {
  const indegree = new Map<string, number>();
  const adjacency = new Map<string, string[]>();
  for (const node of workflow.nodes) indegree.set(node.id, 0);
  for (const edge of workflow.edges) {
    if (!indegree.has(edge.source) || !indegree.has(edge.target)) continue;
    indegree.set(edge.target, (indegree.get(edge.target) ?? 0) + 1);
    adjacency.set(edge.source, [...(adjacency.get(edge.source) ?? []), edge.target]);
  }
  const queue = [...indegree.entries()].filter(([, d]) => d === 0).map(([id]) => id).sort();
  const order: string[] = [];
  while (queue.length) {
    const node = queue.shift()!;
    order.push(node);
    const ready: string[] = [];
    for (const next of adjacency.get(node) ?? []) {
      const degree = (indegree.get(next) ?? 1) - 1;
      indegree.set(next, degree);
      if (degree === 0) ready.push(next);
    }
    queue.push(...ready.sort());
  }
  return order;
}

// ---------------------------------------------------------------------------
// Browser execution engine (mirrors the Rust engine semantics)
// ---------------------------------------------------------------------------

const sleep = (ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms));

type ExecArgs = {
  node: NodeInstance;
  config: Record<string, unknown>;
  ports: Record<string, unknown>;
  vars: Map<string, unknown>;
};
type Executor = (args: ExecArgs) => Promise<Record<string, unknown>> | Record<string, unknown>;

const asNumber = (value: unknown): number => {
  const n = typeof value === 'number' ? value : Number(value);
  return Number.isFinite(n) ? n : NaN;
};

function compare(actual: unknown, operator: string, expected: unknown): boolean {
  switch (operator) {
    case 'eq':
      return JSON.stringify(actual) === JSON.stringify(expected);
    case 'ne':
      return JSON.stringify(actual) !== JSON.stringify(expected);
    case 'gt':
      return asNumber(actual) > asNumber(expected);
    case 'gte':
      return asNumber(actual) >= asNumber(expected);
    case 'lt':
      return asNumber(actual) < asNumber(expected);
    case 'lte':
      return asNumber(actual) <= asNumber(expected);
    case 'contains':
      if (typeof actual === 'string') return actual.includes(String(expected ?? ''));
      if (Array.isArray(actual)) return actual.some((item) => JSON.stringify(item) === JSON.stringify(expected));
      return false;
    case 'exists':
      return actual !== undefined && actual !== null;
    default:
      return false;
  }
}

function getPath(data: unknown, path: string): unknown {
  let current = data;
  for (const segment of path.split('.').filter(Boolean)) {
    if (current === null || current === undefined) return null;
    if (Array.isArray(current)) {
      current = current[Number(segment)];
    } else if (typeof current === 'object') {
      current = (current as Record<string, unknown>)[segment];
    } else {
      return null;
    }
  }
  return current ?? null;
}

const fileUnavailable: Executor = () => {
  throw new Error('File access requires the FlowForge desktop runtime.');
};

const executors: Record<string, Executor> = {
  'trigger.manual': ({ config }) => ({ output: config.payload ?? {} }),
  'data.set_variable': ({ config, ports, vars }) => {
    const name = String(config.name ?? 'variable');
    const value = config.value !== undefined && config.value !== '' ? config.value : ports.input ?? null;
    vars.set(name, value);
    return { output: value };
  },
  'data.json_parse': ({ ports }) => {
    const raw = ports.input ?? null;
    if (typeof raw === 'string') {
      try {
        return { output: JSON.parse(raw) };
      } catch {
        throw new Error('Input is not valid JSON.');
      }
    }
    return { output: raw };
  },
  'data.json_get': ({ config, ports }) => ({ output: getPath(ports.input ?? null, String(config.path ?? '')) }),
  'data.merge': ({ config, ports }) => {
    const a = ports.a ?? null;
    const b = ports.b ?? null;
    if (config.mode === 'object') {
      return { output: { ...(typeof a === 'object' && a ? a : {}), ...(typeof b === 'object' && b ? b : {}) } };
    }
    return { output: [a, b] };
  },
  'data.filter': ({ config, ports }) => {
    const data = ports.input ?? null;
    const actual = config.field ? getPath(data, String(config.field)) : data;
    const expected = config.equals ?? null;
    return JSON.stringify(actual) === JSON.stringify(expected) ? { output: data } : { rejected: data };
  },
  'logic.if': ({ config, ports }) => {
    const data = ports.input ?? null;
    const actual = config.field ? getPath(data, String(config.field)) : data;
    const matched = compare(actual, String(config.operator ?? 'eq'), config.value ?? null);
    return matched ? { true: data } : { false: data };
  },
  'logic.switch': ({ config, ports }) => {
    const data = ports.input ?? null;
    const actual = config.field ? getPath(data, String(config.field)) : data;
    const cases = Array.isArray(config.cases) ? config.cases : [];
    for (const item of cases) {
      const expected = (item as Record<string, unknown>)?.equals ?? null;
      if (JSON.stringify(actual) === JSON.stringify(expected)) return { match: item };
    }
    return { default: data };
  },
  'logic.delay': async ({ config, ports }) => {
    const ms = Math.min(Math.max(0, asNumber(config.ms) || 0), 60_000);
    await sleep(ms);
    return { output: ports.input ?? null };
  },
  'file.read_file': fileUnavailable,
  'file.write_file': fileUnavailable,
  'file.list_directory': fileUnavailable,
  'file.copy_move': fileUnavailable,
  'utility.uuid': () => ({ output: { uuid: crypto.randomUUID(), version: 4 } }),
  'utility.date_time': () => {
    const now = new Date();
    return {
      output: {
        rfc3339: now.toISOString(),
        unix: Math.floor(now.getTime() / 1000),
        date: now.toISOString().slice(0, 10),
        time: now.toISOString().slice(11, 19),
      },
    };
  },
  'utility.string_ops': ({ config, ports }) => {
    const text = typeof ports.input === 'string' ? ports.input : JSON.stringify(ports.input ?? '');
    switch (config.operation) {
      case 'lowercase':
        return { output: text.toLowerCase() };
      case 'trim':
        return { output: text.trim() };
      case 'replace':
        return { output: text.split(String(config.from ?? '')).join(String(config.to ?? '')) };
      case 'split':
        return { output: text.split(String(config.separator ?? ',')) };
      case 'length':
        return { output: [...text].length };
      default:
        return { output: text.toUpperCase() };
    }
  },
  'utility.number_ops': ({ config, ports }) => {
    const a = config.a !== undefined && config.a !== '' ? asNumber(config.a) : asNumber(ports.a ?? 0);
    const b = config.b !== undefined && config.b !== '' ? asNumber(config.b) : asNumber(ports.b ?? 0);
    switch (config.operation) {
      case 'subtract':
        return { output: a - b };
      case 'multiply':
        return { output: a * b };
      case 'divide':
        if (b === 0) throw new Error('Division by zero.');
        return { output: a / b };
      case 'min':
        return { output: Math.min(a, b) };
      case 'max':
        return { output: Math.max(a, b) };
      default:
        return { output: a + b };
    }
  },
  'script.javascript': ({ config, ports }) => {
    const source = String(config.source ?? '');
    if (!source.trim()) throw new Error('Script source is empty.');
    try {
      // Preview-only: the desktop engine runs this in a separate process.
      const fn = new Function('input', source) as (input: unknown) => unknown;
      return { output: fn(ports.input ?? null) ?? null };
    } catch (error) {
      throw new Error(error instanceof Error ? error.message : String(error));
    }
  },
  'script.python': () => {
    throw new Error('Python code runs in the FlowForge desktop runtime.');
  },
  'plugin.example': ({ config, ports }) => ({
    output: {
      plugin: 'example-tools',
      message: String(config.message ?? 'hello from a plugin'),
      input: ports.input ?? null,
    },
  }),
  'http.request': async ({ config }) => {
    const url = String(config.url ?? '');
    if (!/^https?:\/\//i.test(url)) {
      throw new Error(`URL scheme is not allowed: ${url}`);
    }
    const controller = new AbortController();
    const timeoutMs = Math.min(Math.max(Number(config.timeout_ms) || 10_000, 100), 60_000);
    const timer = setTimeout(() => controller.abort(), timeoutMs);
    try {
      const headers =
        config.headers && typeof config.headers === 'object'
          ? (config.headers as Record<string, string>)
          : undefined;
      const body =
        config.body === undefined
          ? undefined
          : typeof config.body === 'string'
            ? config.body
            : JSON.stringify(config.body);
      const response = await fetch(url, {
        method: String(config.method ?? 'GET'),
        headers,
        body,
        signal: controller.signal,
      });
      const text = await response.text();
      let parsed: unknown = text;
      try {
        parsed = JSON.parse(text);
      } catch {
        // keep plain text
      }
      return { body: parsed, status: response.status };
    } finally {
      clearTimeout(timer);
    }
  },
  'logic.loop': ({ config, ports }) => {
    const items = Array.isArray(ports.items)
      ? ports.items
      : Array.isArray(config.items)
        ? config.items
        : ports.items === undefined
          ? []
          : [ports.items];
    const max = Math.min(Math.max(Number(config.max_iterations) || 100, 1), 1000);
    if (items.length > max) {
      throw new Error(`loop requires ${items.length} iterations but max_iterations is ${max}`);
    }
    const operation = String(config.operation ?? 'collect');
    let accumulator = 0;
    const collected: unknown[] = [];
    items.forEach((item, index) => {
      if (operation === 'sum') accumulator += Number(item) || 0;
      else if (operation === 'count') accumulator += 1;
      else if (operation === 'join') collected.push(String(item));
      else if (operation === 'index') collected.push({ index, item });
      else collected.push(item);
    });
    return {
      output: operation === 'sum' || operation === 'count' ? accumulator : collected,
      count: items.length,
    };
  },
  'database.sqlite_query': () => {
    throw new Error('SQLite queries run in the FlowForge desktop runtime.');
  },
};

export interface RunOptions {
  onEvent?: (event: ExecutionEvent) => void;
  isCancelled?: () => boolean;
  nodeTimeoutMs?: number;
  maxConcurrency?: number;
  stepDelayMs?: number;
}

const timestamp = () => new Date().toISOString();

function withTimeout<T>(promise: Promise<T>, ms: number): Promise<T> {
  return Promise.race([
    promise,
    new Promise<T>((_, reject) => setTimeout(() => reject(new Error(`Node timed out after ${ms} ms`)), ms)),
  ]);
}

export async function executeWorkflow(
  workflow: Workflow,
  options: RunOptions = {},
): Promise<ExecutionResult> {
  const startedMs = Date.now();
  const startedAt = timestamp();
  const id = crypto.randomUUID();
  const logs: LogEntry[] = [];
  const records = new Map<string, NodeRecord>();
  const outputs = new Map<string, unknown>();
  const vars = new Map<string, unknown>();
  const emit = options.onEvent ?? (() => undefined);

  const log = (level: LogEntry['level'], message: string, nodeId?: string) => {
    logs.push({ time: timestamp(), level, message, nodeId });
    emit({ kind: 'log', nodeId, message });
  };

  for (const node of workflow.nodes) {
    records.set(node.id, { nodeId: node.id, status: 'pending', durationMs: 0, attempts: 0, outputs: {} });
  }

  log('info', `Workflow "${workflow.name}" started with ${workflow.nodes.length} nodes.`);
  const issues = validateWorkflow(workflow).filter((issue) => issue.severity === 'error');
  if (issues.length) {
    for (const issue of issues) log('error', issue.message, issue.nodeId);
    const finishedAt = timestamp();
    return {
      id,
      workflowId: workflow.id,
      workflowName: workflow.name,
      state: 'failed',
      startedAt,
      finishedAt,
      durationMs: Date.now() - startedMs,
      nodes: [...records.values()],
      logs,
      error: issues.map((issue) => issue.message).join('; '),
    };
  }

  let finalState: ExecutionResult['state'] = 'succeeded';
  let workflowError: string | undefined;
  const levels = topologicalLevels(workflow);
  const concurrency = Math.max(1, options.maxConcurrency ?? 1);

  outer: for (const level of levels) {
    if (options.isCancelled?.()) {
      finalState = 'cancelled';
      break;
    }
    for (let index = 0; index < level.length; index += concurrency) {
      const chunk = level.slice(index, index + concurrency);
      await Promise.all(
        chunk.map(async (nodeId) => {
          const node = workflow.nodes.find((n) => n.id === nodeId);
          const record = records.get(nodeId);
          if (!node || !record) return;
          if (record.status !== 'pending') return;

          const failedUpstream = workflow.edges.some(
            (edge) => edge.target === nodeId && ['failed', 'skipped', 'cancelled'].includes(records.get(edge.source)?.status ?? ''),
          );
          if (failedUpstream) {
            record.status = 'skipped';
            record.error = 'Upstream node failed.';
            emit({ kind: 'node-finish', nodeId, status: 'skipped', record });
            log('warn', `${node.label} skipped because an upstream node failed.`, nodeId);
            return;
          }
          if (options.isCancelled?.()) {
            record.status = 'cancelled';
            emit({ kind: 'node-finish', nodeId, status: 'cancelled', record });
            return;
          }

          const ports: Record<string, unknown> = {};
          for (const edge of workflow.edges.filter((e) => e.target === nodeId)) {
            const value = outputs.get(`${edge.source}:${edge.sourcePort}`);
            if (value === undefined) continue;
            ports[edge.targetPort] =
              ports[edge.targetPort] === undefined
                ? value
                : [...(Array.isArray(ports[edge.targetPort]) ? (ports[edge.targetPort] as unknown[]) : [ports[edge.targetPort]]), value];
          }

          record.status = 'running';
          record.startedAt = timestamp();
          record.attempts = 1;
          emit({ kind: 'node-start', nodeId, status: 'running' });
          log('info', `${node.label} started.`, nodeId);
          if (options.stepDelayMs) await sleep(options.stepDelayMs);

          const startedNode = Date.now();
          try {
            const executor = executors[node.nodeType];
            if (!executor) throw new Error(`No executor for node type ${node.nodeType}`);
            const result = await withTimeout(
              Promise.resolve(executor({ node, config: node.config, ports, vars })),
              options.nodeTimeoutMs ?? 30_000,
            );
            record.status = 'succeeded';
            record.outputs = result;
            for (const [port, value] of Object.entries(result)) {
              outputs.set(`${nodeId}:${port}`, value);
            }
            log('info', `${node.label} succeeded.`, nodeId);
          } catch (error) {
            record.status = 'failed';
            record.error = error instanceof Error ? error.message : String(error);
            log('error', `${node.label} failed: ${record.error}`, nodeId);
          } finally {
            record.finishedAt = timestamp();
            record.durationMs = Date.now() - startedNode;
            emit({ kind: 'node-finish', nodeId, status: record.status, record: { ...record } });
          }
        }),
      );
    }

    const levelFailed = level.some((nodeId) =>
      ['failed', 'cancelled'].includes(records.get(nodeId)?.status ?? ''),
    );
    if (options.isCancelled?.()) {
      finalState = 'cancelled';
      break;
    }
    if (levelFailed) {
      const failedRecord = level.map((id) => records.get(id)).find((r) => r?.status === 'failed');
      if (failedRecord) {
        finalState = 'failed';
        workflowError = failedRecord.error;
      } else {
        finalState = 'cancelled';
      }
      break outer;
    }
  }

  for (const record of records.values()) {
    if (record.status === 'pending') {
      record.status = finalState === 'cancelled' ? 'cancelled' : 'skipped';
    }
  }

  const finishedAt = timestamp();
  log(finalState === 'succeeded' ? 'info' : 'error', `Workflow finished: ${finalState}.`);
  emit({ kind: 'workflow-finish', state: finalState });

  return {
    id,
    workflowId: workflow.id,
    workflowName: workflow.name,
    state: finalState,
    startedAt,
    finishedAt,
    durationMs: Date.now() - startedMs,
    nodes: [...records.values()],
    logs,
    error: workflowError,
  };
}

// ---------------------------------------------------------------------------
// Small graph utilities used by the editor
// ---------------------------------------------------------------------------

export function edgeKey(edge: Pick<Edge, 'source' | 'sourcePort' | 'target' | 'targetPort'>): string {
  return `${edge.source}:${edge.sourcePort}->${edge.target}:${edge.targetPort}`;
}

export function nodeStatusMap(records: NodeRecord[] | undefined): Record<string, NodeStatus> {
  const map: Record<string, NodeStatus> = {};
  for (const record of records ?? []) map[record.nodeId] = record.status;
  return map;
}
