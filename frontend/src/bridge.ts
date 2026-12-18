import type { NodeDefinition, NodeCategory, Port } from './types';

// Backend DTOs (serde uses snake_case field names).
export interface BackendPort {
  id: string;
  name: string;
  kind: 'input' | 'output';
  data_type: string;
  required?: boolean;
}

export interface BackendNodeDefinition {
  type_id: string;
  name: string;
  description: string;
  category: NodeCategory;
  version: number;
  inputs: BackendPort[];
  outputs: BackendPort[];
  config_schema?: { required?: string[] };
  example?: unknown;
}

export interface BackendPluginNode {
  type_id: string;
  name: string;
  description?: string;
  handler?: string | null;
}

export interface BackendPluginView {
  id: string;
  name: string;
  version: string;
  api_version: number;
  description?: string;
  author?: string;
  directory?: string;
  compatible: boolean;
  enabled: boolean;
  nodes?: BackendPluginNode[];
}

export interface BackendPluginDiscovery {
  plugins?: BackendPluginView[];
  problems?: string[];
}

export interface PluginNodeView {
  typeId: string;
  name: string;
  description: string;
  handler: string | null;
}

export interface PluginView {
  id: string;
  name: string;
  version: string;
  apiVersion: number;
  description: string;
  author: string;
  directory: string;
  compatible: boolean;
  enabled: boolean;
  nodes: PluginNodeView[];
}

export interface PluginDiscoveryView {
  plugins: PluginView[];
  problems: string[];
}

/** True when the UI runs inside the Tauri desktop shell. */
export const isTauriRuntime = (): boolean =>
  typeof window !== 'undefined' &&
  ('__TAURI_INTERNALS__' in window || '__TAURI__' in window);

async function invokeCommand<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  const { invoke } = await import('@tauri-apps/api/core');
  return invoke<T>(command, args);
}

const mapPort = (port: BackendPort): Port => ({
  id: port.id,
  name: port.name,
  kind: port.kind,
  dataType: port.data_type as Port['dataType'],
  required: port.required,
});

/** Convert a Rust `NodeDefinition` into the frontend catalog shape. */
export function mapNodeDefinition(raw: BackendNodeDefinition): NodeDefinition {
  return {
    typeId: raw.type_id,
    name: raw.name,
    description: raw.description,
    category: raw.category,
    version: raw.version,
    inputs: (raw.inputs ?? []).map(mapPort),
    outputs: (raw.outputs ?? []).map(mapPort),
    configSchema: { required: raw.config_schema?.required ?? [], fields: [] },
    example: (raw.example as Record<string, unknown>) ?? {},
  };
}

/** Convert a Rust `PluginView` into the frontend shape. */
export function mapPluginView(raw: BackendPluginView): PluginView {
  return {
    id: raw.id,
    name: raw.name,
    version: raw.version,
    apiVersion: raw.api_version,
    description: raw.description ?? '',
    author: raw.author ?? '',
    directory: raw.directory ?? '',
    compatible: Boolean(raw.compatible),
    enabled: Boolean(raw.enabled),
    nodes: (raw.nodes ?? []).map((node) => ({
      typeId: node.type_id,
      name: node.name,
      description: node.description ?? '',
      handler: node.handler ?? null,
    })),
  };
}

/**
 * Plugin commands are only available in the desktop runtime. In the browser
 * preview every call resolves to `null` so the UI can fall back gracefully.
 */
export async function discoverPlugins(): Promise<PluginDiscoveryView | null> {
  if (!isTauriRuntime()) return null;
  const raw = await invokeCommand<BackendPluginDiscovery>('discover_plugins');
  return {
    plugins: (raw.plugins ?? []).map(mapPluginView),
    problems: raw.problems ?? [],
  };
}

export async function listPlugins(): Promise<PluginView[] | null> {
  if (!isTauriRuntime()) return null;
  const raw = await invokeCommand<BackendPluginView[]>('list_plugins');
  return raw.map(mapPluginView);
}

/** Enable a plugin and return the node type ids it contributed. */
export async function enablePlugin(id: string): Promise<string[] | null> {
  if (!isTauriRuntime()) return null;
  return invokeCommand<string[]>('enable_plugin', { id });
}

export async function disablePlugin(id: string): Promise<boolean | null> {
  if (!isTauriRuntime()) return null;
  await invokeCommand<void>('disable_plugin', { id });
  return true;
}

/** Ask the backend for the current node catalog. */
export async function fetchNodeDefinitions(): Promise<NodeDefinition[] | null> {
  if (!isTauriRuntime()) return null;
  const raw = await invokeCommand<BackendNodeDefinition[]>('node_definitions');
  return raw.map(mapNodeDefinition);
}
