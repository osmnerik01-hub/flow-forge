import { describe, expect, it } from 'vitest';
import {
  isTauriRuntime,
  mapNodeDefinition,
  mapPluginView,
  type BackendNodeDefinition,
} from './bridge';

describe('bridge', () => {
  it('detects the browser preview as a non-Tauri runtime', () => {
    expect(isTauriRuntime()).toBe(false);
  });

  it('maps backend node definitions into the frontend catalog shape', () => {
    const raw: BackendNodeDefinition = {
      type_id: 'plugin.demo',
      name: 'Demo',
      description: 'A demo node',
      category: 'plugin',
      version: 1,
      inputs: [{ id: 'input', name: 'Input', kind: 'input', data_type: 'string', required: true }],
      outputs: [{ id: 'output', name: 'Output', kind: 'output', data_type: 'json' }],
      config_schema: { required: ['path'] },
      example: { path: 'a.txt' },
    };
    const mapped = mapNodeDefinition(raw);
    expect(mapped.typeId).toBe('plugin.demo');
    expect(mapped.category).toBe('plugin');
    expect(mapped.inputs[0]).toMatchObject({ id: 'input', dataType: 'string', required: true });
    expect(mapped.outputs[0].dataType).toBe('json');
    expect(mapped.configSchema.required).toEqual(['path']);
    expect(mapped.example).toEqual({ path: 'a.txt' });
  });

  it('maps backend plugin views, including compatibility and enabled state', () => {
    const view = mapPluginView({
      id: 'example-tools',
      name: 'Example Tools',
      version: '0.1.0',
      api_version: 1,
      description: 'demo',
      author: 'FlowForge',
      directory: 'plugins/example-tools',
      compatible: true,
      enabled: false,
      nodes: [{ type_id: 'example.greet', name: 'Greeting', handler: 'nodes/greet.js' }],
    });
    expect(view.id).toBe('example-tools');
    expect(view.apiVersion).toBe(1);
    expect(view.compatible).toBe(true);
    expect(view.enabled).toBe(false);
    expect(view.nodes[0]).toEqual({
      typeId: 'example.greet',
      name: 'Greeting',
      description: '',
      handler: 'nodes/greet.js',
    });
  });
});
