import type { ConfigField, DataType, NodeCategory, NodeDefinition, Port } from './types';

const input = (id: string, name: string, dataType: DataType = 'any', required = false): Port => ({
  id,
  name,
  kind: 'input',
  dataType,
  required,
});

const output = (id: string, name: string, dataType: DataType = 'any'): Port => ({
  id,
  name,
  kind: 'output',
  dataType,
});

const field = (
  key: string,
  label: string,
  type: ConfigField['type'] = 'text',
  extra: Partial<ConfigField> = {},
): ConfigField => ({ key, label, type, ...extra });

interface DefInput {
  typeId: string;
  name: string;
  description: string;
  category: NodeCategory;
  inputs?: Port[];
  outputs?: Port[];
  required?: string[];
  fields?: ConfigField[];
  example?: Record<string, unknown>;
}

const def = (inputDef: DefInput): NodeDefinition => ({
  typeId: inputDef.typeId,
  name: inputDef.name,
  description: inputDef.description,
  category: inputDef.category,
  version: 1,
  inputs: inputDef.inputs ?? [],
  outputs: inputDef.outputs ?? [],
  configSchema: { required: inputDef.required ?? [], fields: inputDef.fields ?? [] },
  example: inputDef.example ?? {},
});

export const NODE_LIBRARY: NodeDefinition[] = [
  def({
    typeId: 'trigger.manual',
    name: 'Manual Trigger',
    description: 'Starts a workflow with an optional JSON payload.',
    category: 'trigger',
    outputs: [output('output', 'Payload')],
    fields: [field('payload', 'Payload', 'json', { placeholder: '{ "hello": "world" }' })],
    example: { payload: { hello: 'world' } },
  }),

  def({
    typeId: 'data.set_variable',
    name: 'Set Variable',
    description: 'Stores a value in the execution variable scope.',
    category: 'data',
    inputs: [input('input', 'Value')],
    outputs: [output('output', 'Value')],
    required: ['name'],
    fields: [
      field('name', 'Variable name', 'text', { placeholder: 'greeting' }),
      field('value', 'Value (JSON)', 'json', { placeholder: 'Optional override' }),
    ],
    example: { name: 'greeting', value: 'hello' },
  }),
  def({
    typeId: 'data.json_parse',
    name: 'JSON Parse',
    description: 'Parses a JSON string into structured data.',
    category: 'data',
    inputs: [input('input', 'Input')],
    outputs: [output('output', 'Parsed', 'json')],
  }),
  def({
    typeId: 'data.json_get',
    name: 'JSON Get',
    description: 'Reads a nested value using a dot path, e.g. user.address.city.',
    category: 'data',
    inputs: [input('input', 'Input', 'json')],
    outputs: [output('output', 'Value')],
    required: ['path'],
    fields: [field('path', 'Path', 'text', { placeholder: 'user.name' })],
    example: { path: 'user.name' },
  }),
  def({
    typeId: 'data.merge',
    name: 'Merge',
    description: 'Merges two inputs into an array or object.',
    category: 'data',
    inputs: [input('a', 'A'), input('b', 'B')],
    outputs: [output('output', 'Merged')],
    fields: [field('mode', 'Mode', 'select', { options: ['array', 'object'] })],
  }),
  def({
    typeId: 'data.filter',
    name: 'Filter',
    description: 'Routes the payload to output when it matches, otherwise rejected.',
    category: 'data',
    inputs: [input('input', 'Input')],
    outputs: [output('output', 'Matched'), output('rejected', 'Rejected')],
    fields: [field('field', 'Field', 'text'), field('equals', 'Equals (JSON)', 'json')],
  }),

  def({
    typeId: 'logic.if',
    name: 'If',
    description: 'Branches on a comparison of a field or the whole payload.',
    category: 'logic',
    inputs: [input('input', 'Input')],
    outputs: [output('true', 'True'), output('false', 'False')],
    fields: [
      field('field', 'Field', 'text'),
      field('operator', 'Operator', 'select', {
        options: ['eq', 'ne', 'gt', 'gte', 'lt', 'lte', 'contains', 'exists'],
      }),
      field('value', 'Value (JSON)', 'json'),
    ],
  }),
  def({
    typeId: 'logic.switch',
    name: 'Switch',
    description: 'Matches the payload against a list of cases.',
    category: 'logic',
    inputs: [input('input', 'Input')],
    outputs: [output('match', 'Matched'), output('default', 'Default')],
    fields: [field('field', 'Field', 'text'), field('cases', 'Cases (JSON array)', 'json')],
  }),
  def({
    typeId: 'logic.delay',
    name: 'Delay',
    description: 'Waits a number of milliseconds, then passes the payload through.',
    category: 'logic',
    inputs: [input('input', 'Input')],
    outputs: [output('output', 'Output')],
    required: ['ms'],
    fields: [field('ms', 'Milliseconds', 'number')],
  }),

  def({
    typeId: 'file.read_file',
    name: 'Read File',
    description: 'Reads a UTF-8 text file inside the workspace (desktop runtime).',
    category: 'file',
    outputs: [output('output', 'Content', 'string')],
    required: ['path'],
    fields: [field('path', 'Path', 'text', { placeholder: 'notes.txt' })],
  }),
  def({
    typeId: 'file.write_file',
    name: 'Write File',
    description: 'Writes text to a file inside the workspace (desktop runtime).',
    category: 'file',
    inputs: [input('input', 'Content')],
    outputs: [output('output', 'Result', 'object')],
    required: ['path'],
    fields: [
      field('path', 'Path', 'text', { placeholder: 'out/result.txt' }),
      field('content', 'Content', 'text'),
    ],
  }),
  def({
    typeId: 'file.list_directory',
    name: 'List Directory',
    description: 'Lists entries of a directory inside the workspace (desktop runtime).',
    category: 'file',
    outputs: [output('output', 'Entries', 'array')],
    required: ['path'],
    fields: [field('path', 'Path', 'text', { placeholder: '.' })],
  }),
  def({
    typeId: 'file.copy_move',
    name: 'Copy / Move File',
    description: 'Copies or moves a file inside the workspace (desktop runtime).',
    category: 'file',
    outputs: [output('output', 'Result', 'object')],
    required: ['from', 'to'],
    fields: [
      field('from', 'From', 'text'),
      field('to', 'To', 'text'),
      field('operation', 'Operation', 'select', { options: ['copy', 'move'] }),
    ],
  }),

  def({
    typeId: 'utility.uuid',
    name: 'UUID',
    description: 'Generates a random UUID v4.',
    category: 'utility',
    outputs: [output('output', 'UUID', 'object')],
  }),
  def({
    typeId: 'utility.date_time',
    name: 'Date / Time',
    description: 'Provides the current date and time.',
    category: 'utility',
    outputs: [output('output', 'Now', 'object')],
  }),
  def({
    typeId: 'utility.string_ops',
    name: 'String Operations',
    description: 'Uppercase, lowercase, trim, replace, split or measure text.',
    category: 'utility',
    inputs: [input('input', 'Text')],
    outputs: [output('output', 'Result')],
    fields: [
      field('operation', 'Operation', 'select', {
        options: ['uppercase', 'lowercase', 'trim', 'replace', 'split', 'length'],
      }),
      field('from', 'Replace from', 'text'),
      field('to', 'Replace to', 'text'),
      field('separator', 'Separator', 'text'),
    ],
  }),
  def({
    typeId: 'utility.number_ops',
    name: 'Number Operations',
    description: 'Adds, subtracts, multiplies, divides or compares two numbers.',
    category: 'utility',
    inputs: [input('a', 'A', 'number'), input('b', 'B', 'number')],
    outputs: [output('output', 'Result', 'number')],
    fields: [
      field('operation', 'Operation', 'select', {
        options: ['add', 'subtract', 'multiply', 'divide', 'min', 'max'],
      }),
      field('a', 'A', 'number'),
      field('b', 'B', 'number'),
    ],
  }),

  def({
    typeId: 'script.javascript',
    name: 'JavaScript Code',
    description:
      'Runs JavaScript in a separate desktop process. The body receives `input` and may return a value.',
    category: 'script',
    inputs: [input('input', 'Input')],
    outputs: [output('output', 'Output')],
    required: ['source'],
    fields: [
      field('source', 'Source', 'code', { placeholder: 'return input.value * 2;' }),
      field('timeout_ms', 'Timeout (ms)', 'number'),
      field('max_output_bytes', 'Max output bytes', 'number'),
      field('allow_network', 'Allow network', 'boolean'),
      field('allow_file_access', 'Allow file access', 'boolean'),
    ],
    example: { source: 'return input.value * 2;' },
  }),
  def({
    typeId: 'script.python',
    name: 'Python Code',
    description:
      'Runs Python in a separate desktop process. Assign the result to `output`.',
    category: 'script',
    inputs: [input('input', 'Input')],
    outputs: [output('output', 'Output')],
    required: ['source'],
    fields: [
      field('source', 'Source', 'code', { placeholder: "output = input['value'] * 2" }),
      field('timeout_ms', 'Timeout (ms)', 'number'),
      field('max_output_bytes', 'Max output bytes', 'number'),
      field('allow_network', 'Allow network', 'boolean'),
      field('allow_file_access', 'Allow file access', 'boolean'),
    ],
    example: { source: "output = input['value'] * 2" },
  }),

  def({
    typeId: 'plugin.example',
    name: 'Example Plugin Node',
    description:
      'Demonstrates the plugin node contract: echoes a message with plugin metadata.',
    category: 'plugin',
    inputs: [input('input', 'Input')],
    outputs: [output('output', 'Output')],
    fields: [field('message', 'Message', 'text', { placeholder: 'hello from a plugin' })],
    example: { message: 'hello from a plugin' },
  }),

  def({
    typeId: 'http.request',
    name: 'HTTP Request',
    description:
      'Performs an HTTP request with a scheme allowlist, timeout and masked logging.',
    category: 'http',
    inputs: [input('body', 'Body')],
    outputs: [output('body', 'Body', 'json'), output('status', 'Status', 'number')],
    required: ['url'],
    fields: [
      field('url', 'URL', 'text', { placeholder: 'https://api.example.com/health' }),
      field('method', 'Method', 'select', {
        options: ['GET', 'POST', 'PUT', 'PATCH', 'DELETE', 'HEAD'],
      }),
      field('headers', 'Headers (JSON object)', 'json'),
      field('body', 'Body', 'json'),
      field('timeout_ms', 'Timeout (ms)', 'number'),
      field('max_response_bytes', 'Max response bytes', 'number'),
    ],
    example: { url: 'https://api.example.com/health', method: 'GET' },
  }),

  def({
    typeId: 'logic.loop',
    name: 'Loop (bounded)',
    description:
      'Iterates over an array with an explicit iteration cap and refuses to run when the cap would be exceeded.',
    category: 'logic',
    inputs: [input('items', 'Items', 'array')],
    outputs: [output('output', 'Output'), output('count', 'Count', 'number')],
    fields: [
      field('operation', 'Operation', 'select', {
        options: ['collect', 'sum', 'count', 'join', 'index'],
      }),
      field('max_iterations', 'Max iterations', 'number'),
      field('items', 'Items (JSON array)', 'json'),
    ],
    example: { operation: 'sum', max_iterations: 100 },
  }),

  def({
    typeId: 'database.sqlite_query',
    name: 'SQLite Query',
    description:
      'Runs a read-only, parameterised SQL query against a SQLite database inside the workspace (desktop runtime).',
    category: 'database',
    outputs: [output('rows', 'Rows', 'array'), output('row_count', 'Row count', 'number')],
    required: ['path', 'sql'],
    fields: [
      field('path', 'Database path', 'text', { placeholder: 'flowforge.db' }),
      field('sql', 'SQL', 'code', { placeholder: 'SELECT * FROM workflows WHERE id = ?' }),
      field('params', 'Parameters (JSON array)', 'json'),
    ],
    example: { path: 'flowforge.db', sql: 'SELECT id, name FROM workflows', params: [] },
  }),
];

export const CATEGORY_LABELS: Record<NodeCategory, string> = {
  trigger: 'Trigger',
  file: 'File',
  data: 'Data',
  logic: 'Logic',
  http: 'HTTP',
  utility: 'Utility',
  database: 'Database',
  script: 'Script',
  plugin: 'Plugin',
};

export const CATEGORY_ORDER: NodeCategory[] = [
  'trigger',
  'data',
  'logic',
  'file',
  'utility',
  'http',
  'database',
  'script',
  'plugin',
];

let dynamicDefinitions: NodeDefinition[] = [];

/**
 * Replace the node definitions contributed by the desktop backend (for
 * example nodes from enabled plugins). Static built-ins always win on id
 * conflicts so the editor stays usable in the browser preview.
 */
export function setDynamicDefinitions(definitions: NodeDefinition[]) {
  dynamicDefinitions = definitions;
}

/** Every node available right now: built-ins plus backend-contributed nodes. */
export function allDefinitions(): NodeDefinition[] {
  const seen = new Set(NODE_LIBRARY.map((definition) => definition.typeId));
  return [...NODE_LIBRARY, ...dynamicDefinitions.filter((definition) => !seen.has(definition.typeId))];
}

export const definitionFor = (typeId: string): NodeDefinition | undefined =>
  allDefinitions().find((definition) => definition.typeId === typeId);
