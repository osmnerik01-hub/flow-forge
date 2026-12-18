import React, { useCallback, useEffect, useMemo, useReducer, useRef, useState } from 'react';
import { executeWorkflow, validateWorkflow } from '../engine';
import { CATEGORY_LABELS, CATEGORY_ORDER, allDefinitions, definitionFor } from '../nodeLibrary';
import type {
  Edge,
  ExecutionResult,
  LogEntry,
  NodeInstance,
  NodeRecord,
  NodeStatus,
  Position,
  Workflow,
} from '../types';
import { Badge, Button, EmptyState } from '../ui';
import { Canvas } from './Canvas';
import { Inspector } from './Inspector';

interface EditorProps {
  workflow: Workflow;
  autosave: boolean;
  onPersist: (workflow: Workflow) => void;
  onExecution: (result: ExecutionResult) => void;
  onToast: (message: string, tone?: 'info' | 'success' | 'error') => void;
}

interface EditorState {
  draft: Workflow;
  past: Workflow[];
  future: Workflow[];
  dirty: boolean;
}

type Action =
  | { type: 'commit'; next: Workflow }
  | { type: 'move'; id: string; position: Position; history: boolean }
  | { type: 'undo' }
  | { type: 'redo' }
  | { type: 'reset'; workflow: Workflow }
  | { type: 'saved' };

const MAX_HISTORY = 60;

function reducer(state: EditorState, action: Action): EditorState {
  switch (action.type) {
    case 'commit':
      if (JSON.stringify(state.draft) === JSON.stringify(action.next)) return state;
      return {
        draft: action.next,
        past: [...state.past, state.draft].slice(-MAX_HISTORY),
        future: [],
        dirty: true,
      };
    case 'move': {
      const nodes = state.draft.nodes.map((node) =>
        node.id === action.id ? { ...node, position: action.position } : node,
      );
      return {
        draft: { ...state.draft, nodes },
        past: action.history ? [...state.past, state.draft].slice(-MAX_HISTORY) : state.past,
        future: action.history ? [] : state.future,
        dirty: true,
      };
    }
    case 'undo': {
      if (!state.past.length) return state;
      const previous = state.past[state.past.length - 1];
      return {
        draft: previous,
        past: state.past.slice(0, -1),
        future: [state.draft, ...state.future].slice(0, MAX_HISTORY),
        dirty: true,
      };
    }
    case 'redo': {
      if (!state.future.length) return state;
      const next = state.future[0];
      return {
        draft: next,
        past: [...state.past, state.draft].slice(-MAX_HISTORY),
        future: state.future.slice(1),
        dirty: true,
      };
    }
    case 'reset':
      return { draft: action.workflow, past: [], future: [], dirty: false };
    case 'saved':
      return { ...state, dirty: false };
    default:
      return state;
  }
}

const uid = (prefix: string) => `${prefix}_${crypto.randomUUID().slice(0, 8)}`;

export function Editor({ workflow, autosave, onPersist, onExecution, onToast }: EditorProps) {
  const [state, dispatch] = useReducer(reducer, {
    draft: workflow,
    past: [],
    future: [],
    dirty: false,
  });
  const [selectedNodeId, setSelectedNodeId] = useState<string | null>(null);
  const [selectedEdgeId, setSelectedEdgeId] = useState<string | null>(null);
  const [statuses, setStatuses] = useState<Record<string, NodeStatus>>({});
  const [records, setRecords] = useState<NodeRecord[]>([]);
  const [logs, setLogs] = useState<LogEntry[]>([]);
  const [running, setRunning] = useState(false);
  const [bottomTab, setBottomTab] = useState<'logs' | 'outputs' | 'validation'>('logs');
  const [bottomOpen, setBottomOpen] = useState(true);
  const [paletteSearch, setPaletteSearch] = useState('');
  const cancelRef = useRef(false);
  const lastMoveRef = useRef(0);
  const importRef = useRef<HTMLInputElement>(null);

  const draft = state.draft;
  const issues = useMemo(() => validateWorkflow(draft), [draft]);
  const selectedNode = draft.nodes.find((node) => node.id === selectedNodeId) ?? null;
  const errorCount = issues.filter((issue) => issue.severity === 'error').length;

  useEffect(() => {
    dispatch({ type: 'reset', workflow });
    setSelectedNodeId(null);
    setSelectedEdgeId(null);
    setStatuses({});
    setRecords([]);
    setLogs([]);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [workflow.id]);

  const commit = useCallback((updater: (current: Workflow) => Workflow) => {
    dispatch({ type: 'commit', next: updater(state.draft) });
  }, [state.draft]);

  const touch = (updater: (current: Workflow) => Workflow) => {
    const next = updater(draft);
    dispatch({ type: 'commit', next: { ...next, metadata: { ...next.metadata, updatedAt: new Date().toISOString() } } });
  };

  const save = useCallback(
    (silent = false) => {
      onPersist({ ...draft, metadata: { ...draft.metadata, updatedAt: new Date().toISOString() } });
      dispatch({ type: 'saved' });
      if (!silent) onToast('Workflow saved', 'success');
    },
    [draft, onPersist, onToast],
  );

  useEffect(() => {
    if (!autosave || !state.dirty) return;
    const timer = setTimeout(() => save(true), 1200);
    return () => clearTimeout(timer);
  }, [autosave, state.dirty, draft, save]);

  const addNode = (typeId: string, position: Position) => {
    const def = definitionFor(typeId);
    if (!def) return;
    const node: NodeInstance = {
      id: uid('node'),
      nodeType: typeId,
      label: def.name,
      config: { ...def.example },
      position,
    };
    touch((current) => ({ ...current, nodes: [...current.nodes, node] }));
    setSelectedNodeId(node.id);
    setSelectedEdgeId(null);
  };

  const moveNode = (id: string, position: Position) => {
    const now = Date.now();
    const history = now - lastMoveRef.current > 500;
    lastMoveRef.current = now;
    dispatch({ type: 'move', id, position, history });
  };

  const connect = (edge: Omit<Edge, 'id'>) => {
    const source = draft.nodes.find((node) => node.id === edge.source);
    const target = draft.nodes.find((node) => node.id === edge.target);
    if (!source || !target) return;
    if (edge.source === edge.target) {
      onToast('A node cannot connect to itself', 'error');
      return;
    }
    if (draft.edges.some((e) => e.source === edge.source && e.sourcePort === edge.sourcePort && e.target === edge.target && e.targetPort === edge.targetPort)) {
      onToast('That connection already exists', 'error');
      return;
    }
    const candidate: Edge = { ...edge, id: uid('edge') };
    const next: Workflow = { ...draft, edges: [...draft.edges, candidate] };
    if (validateWorkflow(next).some((issue) => issue.code === 'cycle')) {
      onToast('Connection would create a cycle', 'error');
      return;
    }
    touch(() => next);
  };

  const deleteNode = (id: string) => {
    touch((current) => ({
      ...current,
      nodes: current.nodes.filter((node) => node.id !== id),
      edges: current.edges.filter((edge) => edge.source !== id && edge.target !== id),
    }));
    setSelectedNodeId(null);
  };

  const duplicateNode = (id: string) => {
    const node = draft.nodes.find((item) => item.id === id);
    if (!node) return;
    const copy: NodeInstance = {
      ...node,
      id: uid('node'),
      label: `${node.label} copy`,
      position: { x: node.position.x + 36, y: node.position.y + 36 },
      config: structuredClone(node.config),
    };
    touch((current) => ({ ...current, nodes: [...current.nodes, copy] }));
    setSelectedNodeId(copy.id);
  };

  const deleteEdge = (id: string) => {
    touch((current) => ({ ...current, edges: current.edges.filter((edge) => edge.id !== id) }));
    setSelectedEdgeId(null);
  };

  const changeNode = (id: string, patch: Partial<NodeInstance>) => {
    touch((current) => ({
      ...current,
      nodes: current.nodes.map((node) => (node.id === id ? { ...node, ...patch } : node)),
    }));
  };

  const changeConfig = (id: string, key: string, value: unknown) => {
    touch((current) => ({
      ...current,
      nodes: current.nodes.map((node) => {
        if (node.id !== id) return node;
        const config = { ...node.config };
        if (value === undefined) delete config[key];
        else config[key] = value;
        return { ...node, config };
      }),
    }));
  };

  const updateWorkflow = (patch: Partial<Workflow>) => {
    dispatch({ type: 'commit', next: { ...draft, ...patch } });
  };

  const run = async () => {
    if (running) return;
    cancelRef.current = false;
    setRunning(true);
    setStatuses({});
    setRecords([]);
    setLogs([]);
    setBottomOpen(true);
    setBottomTab('logs');
    const active: Record<string, NodeStatus> = {};
    const result = await executeWorkflow(draft, {
      maxConcurrency: 2,
      nodeTimeoutMs: 30_000,
      stepDelayMs: 120,
      isCancelled: () => cancelRef.current,
      onEvent: (event) => {
        if (event.kind === 'node-start' && event.nodeId) {
          active[event.nodeId] = 'running';
          setStatuses({ ...active });
        }
        if (event.kind === 'node-finish' && event.nodeId) {
          active[event.nodeId] = event.status ?? 'succeeded';
          setStatuses({ ...active });
        }
        if (event.kind === 'log' && event.message) {
          setLogs((current) => [
            ...current,
            { time: new Date().toISOString(), level: 'info', message: event.message!, nodeId: event.nodeId },
          ]);
        }
      },
    });
    setRunning(false);
    setRecords(result.nodes);
    setLogs(result.logs);
    onExecution(result);
    setBottomTab(result.state === 'succeeded' ? 'outputs' : 'logs');
    onToast(`Execution ${result.state} · ${result.durationMs} ms`, result.state === 'succeeded' ? 'success' : 'error');
  };

  const stop = () => {
    cancelRef.current = true;
    onToast('Cancellation requested', 'info');
  };

  const exportWorkflow = () => {
    const blob = new Blob([JSON.stringify(draft, null, 2)], { type: 'application/json' });
    const url = URL.createObjectURL(blob);
    const link = document.createElement('a');
    link.href = url;
    link.download = `${draft.name.replace(/[^a-z0-9-_]+/gi, '-').toLowerCase() || 'workflow'}.flow.json`;
    link.click();
    URL.revokeObjectURL(url);
    onToast('Workflow exported', 'success');
  };

  const importWorkflow = (file: File) => {
    const reader = new FileReader();
    reader.onload = () => {
      try {
        const parsed = JSON.parse(String(reader.result)) as Workflow;
        if (!parsed || !Array.isArray(parsed.nodes) || !Array.isArray(parsed.edges)) {
          throw new Error('Not a FlowForge workflow document');
        }
        const imported: Workflow = {
          ...parsed,
          id: parsed.id || crypto.randomUUID(),
          schemaVersion: parsed.schemaVersion ?? 1,
          metadata: parsed.metadata ?? { tags: [], createdAt: new Date().toISOString(), updatedAt: new Date().toISOString() },
        };
        dispatch({ type: 'reset', workflow: imported });
        setSelectedNodeId(null);
        onToast(`Imported "${imported.name}"`, 'success');
      } catch (error) {
        onToast(`Import failed: ${error instanceof Error ? error.message : String(error)}`, 'error');
      }
    };
    reader.readAsText(file);
  };

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      const target = event.target as HTMLElement | null;
      const editing = target && ['INPUT', 'TEXTAREA', 'SELECT'].includes(target.tagName);
      if (event.key === 'Escape') {
        setSelectedNodeId(null);
        setSelectedEdgeId(null);
        return;
      }
      if (editing) return;
      if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === 'z') {
        event.preventDefault();
        dispatch({ type: event.shiftKey ? 'redo' : 'undo' });
      } else if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === 'y') {
        event.preventDefault();
        dispatch({ type: 'redo' });
      } else if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === 's') {
        event.preventDefault();
        save();
      } else if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === 'd') {
        event.preventDefault();
        if (selectedNodeId) duplicateNode(selectedNodeId);
      } else if (event.key === 'Delete' || event.key === 'Backspace') {
        if (selectedNodeId) deleteNode(selectedNodeId);
        else if (selectedEdgeId) deleteEdge(selectedEdgeId);
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  });

  const filteredLibrary = allDefinitions().filter(
    (def) =>
      !paletteSearch ||
      def.name.toLowerCase().includes(paletteSearch.toLowerCase()) ||
      def.typeId.toLowerCase().includes(paletteSearch.toLowerCase()) ||
      def.description.toLowerCase().includes(paletteSearch.toLowerCase()),
  );

  const outputs = records.filter((record) => Object.keys(record.outputs).length > 0);

  return (
    <div className="editor">
      <div className="editor-toolbar">
        <div className="toolbar-title">
          <input
            className="workflow-name-input"
            value={draft.name}
            onChange={(event) => updateWorkflow({ name: event.target.value })}
          />
          {state.dirty && <span className="dirty-dot" title="Unsaved changes" />}
          <Badge tone="neutral">{draft.nodes.length} nodes</Badge>
          <Badge tone={errorCount ? 'danger' : 'success'}>
            {errorCount ? `${errorCount} errors` : 'valid'}
          </Badge>
        </div>
        <div className="toolbar-actions">
          <Button size="sm" variant="ghost" onClick={() => dispatch({ type: 'undo' })} disabled={!state.past.length} title="Undo (Ctrl+Z)">
            ↶
          </Button>
          <Button size="sm" variant="ghost" onClick={() => dispatch({ type: 'redo' })} disabled={!state.future.length} title="Redo (Ctrl+Y)">
            ↷
          </Button>
          <Button size="sm" variant="ghost" onClick={() => importRef.current?.click()}>
            Import
          </Button>
          <Button size="sm" variant="ghost" onClick={exportWorkflow}>
            Export
          </Button>
          <Button size="sm" onClick={() => save()} disabled={!state.dirty}>
            Save
          </Button>
          {running ? (
            <Button size="sm" variant="danger" onClick={stop}>
              ■ Stop
            </Button>
          ) : (
            <Button size="sm" variant="primary" onClick={run}>
              ▶ Run
            </Button>
          )}
        </div>
        <input
          ref={importRef}
          type="file"
          accept=".json,.flow.json"
          hidden
          onChange={(event) => {
            const file = event.target.files?.[0];
            if (file) importWorkflow(file);
            event.target.value = '';
          }}
        />
      </div>

      <div className="editor-main">
        <aside className="palette">
          <input
            className="input palette-search"
            placeholder="Search nodes…"
            value={paletteSearch}
            onChange={(event) => setPaletteSearch(event.target.value)}
          />
          <div className="palette-list">
            {CATEGORY_ORDER.map((category) => {
              const items = filteredLibrary.filter((def) => def.category === category);
              if (!items.length) return null;
              return (
                <div key={category} className="palette-group">
                  <h5>{CATEGORY_LABELS[category]}</h5>
                  {items.map((def) => (
                    <button
                      key={def.typeId}
                      className="palette-item"
                      draggable
                      onDragStart={(event) => event.dataTransfer.setData('application/flowforge-node', def.typeId)}
                      onClick={() =>
                        addNode(def.typeId, {
                          x: 120 + (draft.nodes.length % 3) * 280,
                          y: 140 + Math.floor(draft.nodes.length / 3) * 190,
                        })
                      }
                      title={def.description}
                    >
                      <span className={`palette-dot palette-${def.category}`} />
                      <span>{def.name}</span>
                    </button>
                  ))}
                </div>
              );
            })}
            {!filteredLibrary.length && <p className="muted">No nodes match.</p>}
          </div>
        </aside>

        <Canvas
          workflow={draft}
          selectedNodeId={selectedNodeId}
          selectedEdgeId={selectedEdgeId}
          statuses={statuses}
          issues={issues}
          onSelectNode={setSelectedNodeId}
          onSelectEdge={setSelectedEdgeId}
          onMoveNode={moveNode}
          onConnect={connect}
          onDropNode={addNode}
          onDeleteEdge={deleteEdge}
        />

        <Inspector
          workflow={draft}
          selectedNode={selectedNode}
          issues={issues}
          onChangeNode={changeNode}
          onChangeConfig={changeConfig}
          onDeleteNode={deleteNode}
          onDuplicateNode={duplicateNode}
          onUpdateWorkflow={updateWorkflow}
          onSelectNode={setSelectedNodeId}
        />
      </div>

      <div className={`editor-bottom ${bottomOpen ? '' : 'collapsed'}`}>
        <div className="bottom-tabs">
          <button className={bottomTab === 'logs' ? 'active' : ''} onClick={() => setBottomTab('logs')}>
            Logs <span className="count">{logs.length}</span>
          </button>
          <button className={bottomTab === 'outputs' ? 'active' : ''} onClick={() => setBottomTab('outputs')}>
            Outputs <span className="count">{outputs.length}</span>
          </button>
          <button className={bottomTab === 'validation' ? 'active' : ''} onClick={() => setBottomTab('validation')}>
            Validation <span className="count">{issues.length}</span>
          </button>
          <span className="spacer" />
          {running && <span className="running-pill">running…</span>}
          <button className="icon-btn" onClick={() => setBottomOpen((open) => !open)}>
            {bottomOpen ? '▾' : '▴'}
          </button>
        </div>
        {bottomOpen && (
          <div className="bottom-content">
            {bottomTab === 'logs' &&
              (logs.length ? (
                <ul className="log-list">
                  {logs.map((log, index) => (
                    <li key={index} className={`log log-${log.level}`}>
                      <span className="log-time">{log.time.slice(11, 19)}</span>
                      <span className={`log-level level-${log.level}`}>{log.level}</span>
                      {log.nodeId && <span className="log-node">{draft.nodes.find((n) => n.id === log.nodeId)?.label ?? log.nodeId}</span>}
                      <span className="log-message">{log.message}</span>
                    </li>
                  ))}
                </ul>
              ) : (
                <EmptyState title="No logs yet" description="Run the workflow to stream execution logs." />
              ))}
            {bottomTab === 'outputs' &&
              (outputs.length ? (
                <div className="output-grid">
                  {outputs.map((record) => (
                    <div key={record.nodeId} className="output-card">
                      <header>
                        <strong>{draft.nodes.find((n) => n.id === record.nodeId)?.label ?? record.nodeId}</strong>
                        <Badge tone={record.status === 'succeeded' ? 'success' : 'danger'}>{record.status}</Badge>
                        <span className="muted">{record.durationMs} ms</span>
                      </header>
                      <pre>{JSON.stringify(record.outputs, null, 2)}</pre>
                    </div>
                  ))}
                </div>
              ) : (
                <EmptyState title="No outputs yet" description="Node outputs appear here after a run." />
              ))}
            {bottomTab === 'validation' &&
              (issues.length ? (
                <ul className="issue-list">
                  {issues.map((issue, index) => (
                    <li
                      key={index}
                      className={`issue issue-${issue.severity} ${issue.nodeId ? 'clickable' : ''}`}
                      onClick={() => issue.nodeId && setSelectedNodeId(issue.nodeId)}
                    >
                      <span className="issue-code">{issue.code}</span>
                      {issue.message}
                    </li>
                  ))}
                </ul>
              ) : (
                <EmptyState title="Workflow is valid" description="No validation issues found." />
              ))}
          </div>
        )}
      </div>
    </div>
  );
}
