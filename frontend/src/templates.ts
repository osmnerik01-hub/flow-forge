import type { NodeInstance, Workflow } from './types';

interface Template {
  id: string;
  name: string;
  description: string;
  tags: string[];
  build: () => Workflow;
}

let counter = 0;
const node = (
  nodeType: string,
  label: string,
  x: number,
  y: number,
  config: Record<string, unknown> = {},
): NodeInstance => ({
  id: `node_${Date.now().toString(36)}_${(counter++).toString(36)}`,
  nodeType,
  label,
  config,
  position: { x, y },
});

const edge = (source: NodeInstance, sourcePort: string, target: NodeInstance, targetPort: string) => ({
  id: `edge_${Date.now().toString(36)}_${(counter++).toString(36)}`,
  source: source.id,
  sourcePort,
  target: target.id,
  targetPort,
});

const emptyWorkflow = (name: string, description: string, tags: string[]): Workflow => ({
  id: crypto.randomUUID(),
  name,
  description,
  schemaVersion: 1,
  nodes: [],
  edges: [],
  metadata: { tags, createdAt: new Date().toISOString(), updatedAt: new Date().toISOString() },
});

export const TEMPLATES: Template[] = [
  {
    id: 'hello-world',
    name: 'Hello FlowForge',
    description: 'A manual trigger, a string transform and a variable, the smallest useful flow.',
    tags: ['starter', 'data'],
    build: () => {
      const workflow = emptyWorkflow('Hello FlowForge', 'My first workflow.', ['starter']);
      const trigger = node('trigger.manual', 'Start', 80, 160, { payload: { name: 'world' } });
      const upper = node('utility.string_ops', 'Uppercase', 380, 160, { operation: 'uppercase' });
      const variable = node('data.set_variable', 'Store greeting', 680, 160, { name: 'greeting' });
      workflow.nodes = [trigger, upper, variable];
      workflow.edges = [
        edge(trigger, 'output', upper, 'input'),
        edge(upper, 'output', variable, 'input'),
      ];
      return workflow;
    },
  },
  {
    id: 'branching',
    name: 'Branching Router',
    description: 'Routes a payload down the true or false branch based on a numeric threshold.',
    tags: ['logic', 'starter'],
    build: () => {
      const workflow = emptyWorkflow('Branching Router', 'Route on a threshold.', ['logic']);
      const trigger = node('trigger.manual', 'Start', 80, 200, { payload: { count: 12 } });
      const branch = node('logic.if', 'Count > 10?', 360, 200, { field: 'count', operator: 'gt', value: 10 });
      const big = node('data.set_variable', 'Big bucket', 660, 100, { name: 'bucket', value: 'big' });
      const small = node('data.set_variable', 'Small bucket', 660, 300, { name: 'bucket', value: 'small' });
      workflow.nodes = [trigger, branch, big, small];
      workflow.edges = [
        edge(trigger, 'output', branch, 'input'),
        edge(branch, 'true', big, 'input'),
        edge(branch, 'false', small, 'input'),
      ];
      return workflow;
    },
  },
  {
    id: 'json-pipeline',
    name: 'JSON Pipeline',
    description: 'Parses a JSON string, extracts a nested field and stores it as a variable.',
    tags: ['data', 'json'],
    build: () => {
      const workflow = emptyWorkflow('JSON Pipeline', 'Parse and extract.', ['data']);
      const trigger = node('trigger.manual', 'Start', 80, 160, {
        payload: '{"user":{"name":"Ada","role":"engineer"}}',
      });
      const parse = node('data.json_parse', 'Parse JSON', 360, 160);
      const get = node('data.json_get', 'Get user.name', 640, 160, { path: 'user.name' });
      const store = node('data.set_variable', 'Store name', 920, 160, { name: 'userName' });
      workflow.nodes = [trigger, parse, get, store];
      workflow.edges = [
        edge(trigger, 'output', parse, 'input'),
        edge(parse, 'output', get, 'input'),
        edge(get, 'output', store, 'input'),
      ];
      return workflow;
    },
  },
  {
    id: 'math-checks',
    name: 'Math & UUID',
    description: 'Combines two numbers, generates an id and merges everything into an object.',
    tags: ['utility'],
    build: () => {
      const workflow = emptyWorkflow('Math & UUID', 'Numbers and ids.', ['utility']);
      const trigger = node('trigger.manual', 'Start', 80, 200, { payload: 40 });
      const math = node('utility.number_ops', 'Add 2', 360, 120, { operation: 'add', b: 2 });
      const uuid = node('utility.uuid', 'New id', 360, 320);
      const merge = node('data.merge', 'Merge result', 680, 220, { mode: 'object' });
      workflow.nodes = [trigger, math, uuid, merge];
      workflow.edges = [
        edge(trigger, 'output', math, 'a'),
        edge(math, 'output', merge, 'a'),
        edge(uuid, 'output', merge, 'b'),
      ];
      return workflow;
    },
  },
];

export const templateById = (id: string) => TEMPLATES.find((template) => template.id === id);
