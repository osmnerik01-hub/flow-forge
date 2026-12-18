import { describe, expect, it } from 'vitest';
import { executeWorkflow, validateWorkflow } from './engine';
import type { Edge, NodeInstance, Workflow } from './types';

const workflow = (): Workflow => ({
  id: 'wf-test',
  name: 'test workflow',
  description: '',
  schemaVersion: 1,
  nodes: [],
  edges: [],
  metadata: { tags: [], createdAt: '', updatedAt: '' },
});

const node = (id: string, nodeType: string, config: Record<string, unknown> = {}): NodeInstance => ({
  id,
  nodeType,
  label: id,
  config,
  position: { x: 0, y: 0 },
});

const edge = (id: string, source: string, sourcePort: string, target: string, targetPort: string): Edge => ({
  id,
  source,
  sourcePort,
  target,
  targetPort,
});

describe('workflow validation', () => {
  it('reports a cycle', () => {
    const wf = workflow();
    wf.nodes = [
      node('a', 'data.set_variable', { name: 'a' }),
      node('b', 'data.set_variable', { name: 'b' }),
    ];
    wf.edges = [
      edge('e1', 'a', 'output', 'b', 'input'),
      edge('e2', 'b', 'output', 'a', 'input'),
    ];
    expect(validateWorkflow(wf).some((issue) => issue.code === 'cycle')).toBe(true);
  });

  it('reports an edge that references a missing node', () => {
    const wf = workflow();
    wf.nodes = [node('b', 'data.set_variable', { name: 'b' })];
    wf.edges = [edge('e1', 'missing', 'output', 'b', 'input')];
    expect(validateWorkflow(wf).some((issue) => issue.code === 'missing_endpoint')).toBe(true);
  });

  it('reports unknown node types', () => {
    const wf = workflow();
    wf.nodes = [node('x', 'does.not.exist')];
    expect(validateWorkflow(wf).some((issue) => issue.code === 'unknown_node_type')).toBe(true);
  });

  it('reports a missing required config value', () => {
    const wf = workflow();
    wf.nodes = [node('s', 'data.set_variable', {})];
    const issues = validateWorkflow(wf);
    expect(issues.some((issue) => issue.code === 'missing_config' && issue.nodeId === 's')).toBe(true);
  });
});

describe('workflow execution', () => {
  it('runs a trigger -> math chain and exposes node outputs', async () => {
    const wf = workflow();
    wf.nodes = [
      node('t', 'trigger.manual', { payload: 10 }),
      node('n', 'utility.number_ops', { operation: 'add', b: 5 }),
    ];
    wf.edges = [edge('e1', 't', 'output', 'n', 'a')];
    const result = await executeWorkflow(wf);
    expect(result.state).toBe('succeeded');
    const record = result.nodes.find((item) => item.nodeId === 'n');
    expect(record?.outputs.output).toBe(15);
  });

  it('fails an over-limit loop instead of iterating forever', async () => {
    const wf = workflow();
    wf.nodes = [
      node('t', 'trigger.manual', { payload: [1, 2, 3] }),
      node('l', 'logic.loop', { max_iterations: 2 }),
    ];
    wf.edges = [edge('e1', 't', 'output', 'l', 'items')];
    const result = await executeWorkflow(wf);
    expect(result.state).toBe('failed');
    expect(result.nodes.find((item) => item.nodeId === 'l')?.error).toContain('max_iterations');
  });

  it('reports a failing node and skips its downstream node', async () => {
    const wf = workflow();
    wf.nodes = [
      node('t', 'trigger.manual', { payload: 10 }),
      node('n', 'utility.number_ops', { operation: 'divide', b: 0 }),
      node('s', 'data.set_variable', { name: 'x' }),
    ];
    wf.edges = [edge('e1', 't', 'output', 'n', 'a'), edge('e2', 'n', 'output', 's', 'input')];
    const result = await executeWorkflow(wf);
    expect(result.state).toBe('failed');
    expect(result.nodes.find((item) => item.nodeId === 'n')?.status).toBe('failed');
    expect(result.nodes.find((item) => item.nodeId === 's')?.status).toBe('skipped');
  });
});
