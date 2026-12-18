import type { ExecutionResult, Settings, Workflow } from './types';

const KEYS = {
  workflows: 'flowforge.workflows.v1',
  executions: 'flowforge.executions.v1',
  settings: 'flowforge.settings.v1',
} as const;

const read = <T>(key: string, fallback: T): T => {
  try {
    const raw = localStorage.getItem(key);
    return raw ? (JSON.parse(raw) as T) : fallback;
  } catch {
    return fallback;
  }
};

const write = (key: string, value: unknown) => {
  try {
    localStorage.setItem(key, JSON.stringify(value));
  } catch {
    // Storage may be full or unavailable; the UI keeps working in memory.
  }
};

export const DEFAULT_SETTINGS: Settings = {
  theme: 'dark',
  autosave: true,
  maxConcurrency: 2,
  nodeTimeoutMs: 30_000,
  workspace: '.',
};

export const loadWorkflows = (): Workflow[] => read<Workflow[]>(KEYS.workflows, []);
export const saveWorkflows = (workflows: Workflow[]) => write(KEYS.workflows, workflows);

export const upsertWorkflow = (workflow: Workflow): Workflow[] => {
  const workflows = loadWorkflows();
  const index = workflows.findIndex((item) => item.id === workflow.id);
  const next = [...workflows];
  if (index >= 0) next[index] = workflow;
  else next.unshift(workflow);
  saveWorkflows(next);
  return next;
};

export const removeWorkflow = (id: string): Workflow[] => {
  const next = loadWorkflows().filter((workflow) => workflow.id !== id);
  saveWorkflows(next);
  return next;
};

export const loadExecutions = (): ExecutionResult[] => read<ExecutionResult[]>(KEYS.executions, []);
export const saveExecutions = (executions: ExecutionResult[]) =>
  write(KEYS.executions, executions.slice(0, 50));

export const appendExecution = (execution: ExecutionResult): ExecutionResult[] => {
  const next = [execution, ...loadExecutions()].slice(0, 50);
  saveExecutions(next);
  return next;
};

export const loadSettings = (): Settings => ({ ...DEFAULT_SETTINGS, ...read<Partial<Settings>>(KEYS.settings, {}) });
export const saveSettings = (settings: Settings) => write(KEYS.settings, settings);

export const exportAllData = () => ({
  exportedAt: new Date().toISOString(),
  workflows: loadWorkflows(),
  executions: loadExecutions(),
  settings: loadSettings(),
});

export const clearAllData = () => {
  for (const key of Object.values(KEYS)) localStorage.removeItem(key);
};
