import React, { useEffect, useMemo, useState } from 'react';
import { CATEGORY_LABELS, CATEGORY_ORDER, allDefinitions } from './nodeLibrary';
import { TEMPLATES } from './templates';
import {
  appendExecution,
  clearAllData,
  exportAllData,
  loadExecutions,
  loadSettings,
  loadWorkflows,
  removeWorkflow,
  saveExecutions,
  saveSettings,
  upsertWorkflow,
} from './storage';
import type { ExecutionResult, NodeInstance, Settings, Workflow } from './types';
import { Badge, Button, EmptyState, Field, Modal, SectionHeader, Toggle } from './ui';
import { Editor } from './components/Editor';
import { Executions } from './components/Executions';
import { PluginsPanel } from './components/PluginsPanel';

type View = 'dashboard' | 'editor' | 'library' | 'executions' | 'templates' | 'settings';
type ToastTone = 'info' | 'success' | 'error';
interface Toast {
  id: number;
  message: string;
  tone: ToastTone;
}

const NAV: { id: View; label: string; icon: string }[] = [
  { id: 'dashboard', label: 'Dashboard', icon: '◈' },
  { id: 'editor', label: 'Workflow Editor', icon: '⌘' },
  { id: 'library', label: 'Node Library', icon: '▦' },
  { id: 'executions', label: 'Executions', icon: '⚡' },
  { id: 'templates', label: 'Templates', icon: '❐' },
  { id: 'settings', label: 'Settings', icon: '⚙' },
];

const makeWorkflow = (name = 'Untitled workflow'): Workflow => {
  const trigger: NodeInstance = {
    id: `node_${crypto.randomUUID().slice(0, 8)}`,
    nodeType: 'trigger.manual',
    label: 'Start',
    config: { payload: {} },
    position: { x: 120, y: 180 },
  };
  const now = new Date().toISOString();
  return {
    id: crypto.randomUUID(),
    name,
    description: '',
    schemaVersion: 1,
    nodes: [trigger],
    edges: [],
    metadata: { tags: [], createdAt: now, updatedAt: now },
  };
};

export default function App() {
  const [view, setView] = useState<View>('dashboard');
  const [workflows, setWorkflows] = useState<Workflow[]>(() => loadWorkflows());
  const [executions, setExecutions] = useState<ExecutionResult[]>(() => loadExecutions());
  const [settings, setSettings] = useState<Settings>(() => loadSettings());
  const [activeWorkflow, setActiveWorkflow] = useState<Workflow | null>(null);
  const [toasts, setToasts] = useState<Toast[]>([]);
  const [librarySearch, setLibrarySearch] = useState('');
  const [libraryCategory, setLibraryCategory] = useState<string>('all');
  const [confirmClear, setConfirmClear] = useState(false);
  const [catalogVersion, setCatalogVersion] = useState(0);

  useEffect(() => {
    document.documentElement.dataset.theme = settings.theme;
  }, [settings.theme]);

  const toast = (message: string, tone: ToastTone = 'info') => {
    const id = Date.now() + Math.random();
    setToasts((current) => [...current, { id, message, tone }]);
    setTimeout(() => setToasts((current) => current.filter((item) => item.id !== id)), 3200);
  };

  const updateSettings = (patch: Partial<Settings>) => {
    const next = { ...settings, ...patch };
    setSettings(next);
    saveSettings(next);
  };

  const openWorkflow = (workflow: Workflow) => {
    setActiveWorkflow(workflow);
    setView('editor');
  };

  const startNewWorkflow = () => {
    const workflow = makeWorkflow();
    setWorkflows(upsertWorkflow(workflow));
    openWorkflow(workflow);
  };

  const startFromTemplate = (templateId: string) => {
    const template = TEMPLATES.find((item) => item.id === templateId);
    if (!template) return;
    const workflow = template.build();
    setWorkflows(upsertWorkflow(workflow));
    openWorkflow(workflow);
    toast(`Created "${workflow.name}" from template`, 'success');
  };

  const persistWorkflow = (workflow: Workflow) => {
    setWorkflows(upsertWorkflow(workflow));
    setActiveWorkflow(workflow);
  };

  const deleteWorkflow = (id: string) => {
    setWorkflows(removeWorkflow(id));
    if (activeWorkflow?.id === id) setActiveWorkflow(null);
    toast('Workflow deleted');
  };

  const duplicateWorkflow = (workflow: Workflow) => {
    const copy: Workflow = {
      ...structuredClone(workflow),
      id: crypto.randomUUID(),
      name: `${workflow.name} copy`,
      metadata: { ...workflow.metadata, updatedAt: new Date().toISOString() },
    };
    setWorkflows(upsertWorkflow(copy));
    toast('Workflow duplicated', 'success');
  };

  const recordExecution = (result: ExecutionResult) => {
    setExecutions(appendExecution(result));
  };

  const stats = useMemo(() => {
    const totalNodes = workflows.reduce((sum, workflow) => sum + workflow.nodes.length, 0);
    const succeeded = executions.filter((execution) => execution.state === 'succeeded').length;
    const successRate = executions.length ? Math.round((succeeded / executions.length) * 100) : 0;
    return { workflows: workflows.length, nodes: totalNodes, executions: executions.length, successRate };
  }, [workflows, executions]);

  const filteredLibrary = allDefinitions().filter(
    (def) =>
      (libraryCategory === 'all' || def.category === libraryCategory) &&
      (!librarySearch ||
        def.name.toLowerCase().includes(librarySearch.toLowerCase()) ||
        def.description.toLowerCase().includes(librarySearch.toLowerCase()) ||
        def.typeId.toLowerCase().includes(librarySearch.toLowerCase())),
  );

  return (
    <div className="app">
      <aside className="sidebar">
        <div className="brand">
          <div className="brand-mark">FF</div>
          <div>
            <strong>FlowForge</strong>
            <span>Automation Studio</span>
          </div>
        </div>
        <nav className="nav">
          {NAV.map((item) => (
            <button
              key={item.id}
              className={`nav-item ${view === item.id ? 'active' : ''}`}
              onClick={() => setView(item.id)}
            >
              <span className="nav-icon">{item.icon}</span>
              {item.label}
            </button>
          ))}
        </nav>
        <div className="sidebar-footer">
          <button
            className="theme-toggle"
            onClick={() => updateSettings({ theme: settings.theme === 'dark' ? 'light' : 'dark' })}
          >
            {settings.theme === 'dark' ? '☾ Dark' : '☀ Light'}
          </button>
          <span className="version">v0.1.0 · local-first</span>
        </div>
      </aside>

      <main className="content">
        {view === 'dashboard' && (
          <div className="page">
            <SectionHeader
              title="Dashboard"
              subtitle="Your local automation workspace at a glance."
              action={
                <div className="row gap">
                  <Button variant="ghost" onClick={() => setView('templates')}>
                    Browse templates
                  </Button>
                  <Button variant="primary" onClick={startNewWorkflow}>
                    + New workflow
                  </Button>
                </div>
              }
            />

            <div className="stat-grid">
              <div className="stat-card">
                <span>Workflows</span>
                <strong>{stats.workflows}</strong>
                <small>saved locally</small>
              </div>
              <div className="stat-card">
                <span>Nodes</span>
                <strong>{stats.nodes}</strong>
                <small>across all workflows</small>
              </div>
              <div className="stat-card">
                <span>Executions</span>
                <strong>{stats.executions}</strong>
                <small>recorded runs</small>
              </div>
              <div className="stat-card">
                <span>Success rate</span>
                <strong>{stats.successRate}%</strong>
                <small>of recorded runs</small>
              </div>
            </div>

            <div className="dashboard-grid">
              <section className="panel">
                <header className="panel-header">
                  <h3>Recent workflows</h3>
                  <Button size="sm" variant="ghost" onClick={() => setView('editor')}>
                    Open editor
                  </Button>
                </header>
                {workflows.length ? (
                  <ul className="workflow-list">
                    {workflows.slice(0, 6).map((workflow) => (
                      <li key={workflow.id}>
                        <button className="workflow-row" onClick={() => openWorkflow(workflow)}>
                          <span className="workflow-avatar">{workflow.name.slice(0, 2).toUpperCase()}</span>
                          <span className="workflow-info">
                            <strong>{workflow.name}</strong>
                            <small>
                              {workflow.nodes.length} nodes · {workflow.edges.length} edges ·{' '}
                              {new Date(workflow.metadata.updatedAt).toLocaleDateString()}
                            </small>
                          </span>
                          <Badge tone="neutral">{workflow.metadata.tags[0] ?? 'workflow'}</Badge>
                        </button>
                        <div className="row-actions">
                          <button className="icon-btn" title="Duplicate" onClick={() => duplicateWorkflow(workflow)}>
                            ⧉
                          </button>
                          <button className="icon-btn danger" title="Delete" onClick={() => deleteWorkflow(workflow.id)}>
                            ⌫
                          </button>
                        </div>
                      </li>
                    ))}
                  </ul>
                ) : (
                  <EmptyState
                    title="No workflows yet"
                    description="Create one from scratch or start from a template."
                    action={
                      <Button variant="primary" onClick={startNewWorkflow}>
                        Create your first workflow
                      </Button>
                    }
                  />
                )}
              </section>

              <section className="panel">
                <header className="panel-header">
                  <h3>Latest executions</h3>
                  <Button size="sm" variant="ghost" onClick={() => setView('executions')}>
                    View all
                  </Button>
                </header>
                {executions.length ? (
                  <ul className="mini-executions">
                    {executions.slice(0, 6).map((execution) => (
                      <li key={execution.id}>
                        <span className={`mini-state state-${execution.state}`} />
                        <div>
                          <strong>{execution.workflowName}</strong>
                          <small>{new Date(execution.startedAt).toLocaleString()}</small>
                        </div>
                        <span className="muted">{execution.durationMs} ms</span>
                      </li>
                    ))}
                  </ul>
                ) : (
                  <EmptyState title="Nothing ran yet" description="Execution history shows up after you run a workflow." />
                )}
              </section>
            </div>
          </div>
        )}

        {view === 'editor' && (
          activeWorkflow ? (
            <Editor
              key={`${activeWorkflow.id}-${catalogVersion}`}
              workflow={activeWorkflow}
              autosave={settings.autosave}
              onPersist={persistWorkflow}
              onExecution={recordExecution}
              onToast={toast}
            />
          ) : (
            <div className="page">
              <SectionHeader title="Workflow Editor" subtitle="Open a workflow or create a new one." />
              <div className="editor-placeholder">
                <EmptyState
                  icon="⌘"
                  title="No workflow open"
                  description="Pick one of your workflows, start a blank one, or use a template."
                  action={
                    <div className="row gap center">
                      <Button variant="primary" onClick={startNewWorkflow}>
                        + New workflow
                      </Button>
                      <Button variant="ghost" onClick={() => setView('templates')}>
                        Browse templates
                      </Button>
                    </div>
                  }
                />
                {workflows.length > 0 && (
                  <div className="open-list">
                    {workflows.map((workflow) => (
                      <button key={workflow.id} className="open-item" onClick={() => openWorkflow(workflow)}>
                        <strong>{workflow.name}</strong>
                        <span>
                          {workflow.nodes.length} nodes · updated {new Date(workflow.metadata.updatedAt).toLocaleDateString()}
                        </span>
                      </button>
                    ))}
                  </div>
                )}
              </div>
            </div>
          )
        )}

        {view === 'library' && (
          <div className="page">
            <SectionHeader
              title="Node Library"
              subtitle={`${allDefinitions().length} nodes across ${CATEGORY_ORDER.filter((c) => allDefinitions().some((d) => d.category === c)).length} categories.`}
            />
            <div className="library-toolbar">
              <input
                className="input"
                placeholder="Search nodes…"
                value={librarySearch}
                onChange={(event) => setLibrarySearch(event.target.value)}
              />
              <div className="chips">
                <button className={`chip ${libraryCategory === 'all' ? 'active' : ''}`} onClick={() => setLibraryCategory('all')}>
                  All
                </button>
                {CATEGORY_ORDER.filter((category) => allDefinitions().some((def) => def.category === category)).map((category) => (
                  <button
                    key={category}
                    className={`chip ${libraryCategory === category ? 'active' : ''}`}
                    onClick={() => setLibraryCategory(category)}
                  >
                    {CATEGORY_LABELS[category]}
                  </button>
                ))}
              </div>
            </div>
            <div className="node-grid">
              {filteredLibrary.map((def) => (
                <article key={def.typeId} className="node-card-static">
                  <header>
                    <span className={`palette-dot palette-${def.category}`} />
                    <h3>{def.name}</h3>
                    <Badge tone="type">{CATEGORY_LABELS[def.category]}</Badge>
                  </header>
                  <code className="node-type-id">{def.typeId}</code>
                  <p>{def.description}</p>
                  <div className="node-port-summary">
                    <span>{def.inputs.length} in</span>
                    <span>{def.outputs.length} out</span>
                    <span>v{def.version}</span>
                  </div>
                </article>
              ))}
              {!filteredLibrary.length && <EmptyState title="No nodes found" description="Try a different search or category." />}
            </div>
          </div>
        )}

        {view === 'executions' && (
          <Executions
            executions={executions}
            onClear={() => {
              saveExecutions([]);
              setExecutions([]);
              toast('Execution history cleared');
            }}
          />
        )}

        {view === 'templates' && (
          <div className="page">
            <SectionHeader title="Templates" subtitle="Ready-made workflows you can open and adapt." />
            <div className="template-grid">
              {TEMPLATES.map((template) => {
                const workflow = template.build();
                return (
                  <article key={template.id} className="template-card">
                    <header>
                      <h3>{template.name}</h3>
                      <div className="row gap">
                        {template.tags.map((tag) => (
                          <Badge key={tag} tone="neutral">
                            {tag}
                          </Badge>
                        ))}
                      </div>
                    </header>
                    <p>{template.description}</p>
                    <ul className="template-nodes">
                      {workflow.nodes.map((node) => (
                        <li key={node.id}>
                          <span className="template-node-dot" />
                          {node.label}
                        </li>
                      ))}
                    </ul>
                    <footer>
                      <span className="muted">{workflow.nodes.length} nodes · {workflow.edges.length} connections</span>
                      <Button variant="primary" size="sm" onClick={() => startFromTemplate(template.id)}>
                        Use template
                      </Button>
                    </footer>
                  </article>
                );
              })}
            </div>
          </div>
        )}

        {view === 'settings' && (
          <div className="page settings-page">
            <SectionHeader title="Settings" subtitle="Preferences are stored locally on this machine." />
            <section className="panel settings-panel">
              <h3>Appearance</h3>
              <div className="setting-row">
                <div>
                  <strong>Theme</strong>
                  <p>Switch between the dark and light studio themes.</p>
                </div>
                <div className="segmented">
                  <button className={settings.theme === 'dark' ? 'active' : ''} onClick={() => updateSettings({ theme: 'dark' })}>
                    Dark
                  </button>
                  <button className={settings.theme === 'light' ? 'active' : ''} onClick={() => updateSettings({ theme: 'light' })}>
                    Light
                  </button>
                </div>
              </div>
              <div className="setting-row">
                <div>
                  <strong>Autosave</strong>
                  <p>Persist editor changes automatically after a short delay.</p>
                </div>
                <Toggle checked={settings.autosave} onChange={(value) => updateSettings({ autosave: value })} />
              </div>
            </section>

            <section className="panel settings-panel">
              <h3>Execution</h3>
              <div className="settings-grid">
                <Field label="Max concurrency" hint="Parallel nodes per wave in the desktop engine.">
                  <input
                    className="input"
                    type="number"
                    min={1}
                    max={16}
                    value={settings.maxConcurrency}
                    onChange={(event) => updateSettings({ maxConcurrency: Number(event.target.value) })}
                  />
                </Field>
                <Field label="Node timeout (ms)">
                  <input
                    className="input"
                    type="number"
                    min={100}
                    step={100}
                    value={settings.nodeTimeoutMs}
                    onChange={(event) => updateSettings({ nodeTimeoutMs: Number(event.target.value) })}
                  />
                </Field>
              </div>
            </section>

            <PluginsPanel onCatalogChanged={() => setCatalogVersion((version) => version + 1)} />

            <section className="panel settings-panel">
              <h3>Workspace</h3>
              <Field label="Allowed file workspace" hint="File nodes are sandboxed to this directory by the Rust backend.">
                <input
                  className="input"
                  value={settings.workspace}
                  onChange={(event) => updateSettings({ workspace: event.target.value })}
                />
              </Field>
            </section>

            <section className="panel settings-panel">
              <h3>Data</h3>
              <div className="setting-row">
                <div>
                  <strong>Export data</strong>
                  <p>Download workflows, execution history and settings as JSON.</p>
                </div>
                <Button
                  onClick={() => {
                    const blob = new Blob([JSON.stringify(exportAllData(), null, 2)], { type: 'application/json' });
                    const url = URL.createObjectURL(blob);
                    const link = document.createElement('a');
                    link.href = url;
                    link.download = 'flowforge-export.json';
                    link.click();
                    URL.revokeObjectURL(url);
                    toast('Data exported', 'success');
                  }}
                >
                  Export
                </Button>
              </div>
              <div className="setting-row">
                <div>
                  <strong>Reset local data</strong>
                  <p>Removes workflows, executions and settings from this browser profile.</p>
                </div>
                <Button variant="danger" onClick={() => setConfirmClear(true)}>
                  Clear data
                </Button>
              </div>
            </section>
          </div>
        )}
      </main>

      <footer className="statusbar">
        <span>FlowForge · Visual Workflow Automation Studio</span>
        <span className="statusbar-center">{NAV.find((item) => item.id === view)?.label}</span>
        <span>Rust engine · React UI · local-first</span>
      </footer>

      <div className="toasts">
        {toasts.map((item) => (
          <div key={item.id} className={`toast toast-${item.tone}`}>
            {item.message}
          </div>
        ))}
      </div>

      <Modal
        open={confirmClear}
        title="Clear all local data?"
        onClose={() => setConfirmClear(false)}
        footer={
          <>
            <Button variant="ghost" onClick={() => setConfirmClear(false)}>
              Cancel
            </Button>
            <Button
              variant="danger"
              onClick={() => {
                clearAllData();
                setWorkflows([]);
                setExecutions([]);
                setSettings(loadSettings());
                setActiveWorkflow(null);
                setConfirmClear(false);
                toast('Local data cleared');
              }}
            >
              Clear everything
            </Button>
          </>
        }
      >
        <p>This removes all saved workflows, execution history and settings from this profile. It cannot be undone.</p>
      </Modal>
    </div>
  );
}
