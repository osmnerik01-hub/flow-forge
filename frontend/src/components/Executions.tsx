import React, { useState } from 'react';
import type { ExecutionResult } from '../types';
import { Badge, Button, EmptyState, SectionHeader } from '../ui';

interface ExecutionsProps {
  executions: ExecutionResult[];
  onClear: () => void;
}

const stateTone = (state: ExecutionResult['state']) =>
  state === 'succeeded' ? 'success' : state === 'failed' ? 'danger' : state === 'cancelled' ? 'warning' : 'neutral';

export function Executions({ executions, onClear }: ExecutionsProps) {
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [filter, setFilter] = useState<'all' | ExecutionResult['state']>('all');

  const filtered = executions.filter((execution) => filter === 'all' || execution.state === filter);
  const selected = executions.find((execution) => execution.id === selectedId) ?? null;

  return (
    <div className="page executions-page">
      <SectionHeader
        title="Executions"
        subtitle="History of workflow runs, node timings and captured logs."
        action={
          <div className="row gap">
            <select className="input compact" value={filter} onChange={(event) => setFilter(event.target.value as typeof filter)}>
              <option value="all">All states</option>
              <option value="succeeded">Succeeded</option>
              <option value="failed">Failed</option>
              <option value="cancelled">Cancelled</option>
            </select>
            <Button size="sm" variant="danger" onClick={onClear} disabled={!executions.length}>
              Clear history
            </Button>
          </div>
        }
      />

      {!executions.length ? (
        <EmptyState
          icon="⚡"
          title="No executions yet"
          description="Run a workflow in the editor and its history will appear here."
        />
      ) : (
        <div className="split">
          <div className="execution-list">
            {filtered.map((execution) => (
              <button
                key={execution.id}
                className={`execution-row ${selectedId === execution.id ? 'selected' : ''}`}
                onClick={() => setSelectedId(execution.id)}
              >
                <div className="execution-main">
                  <strong>{execution.workflowName}</strong>
                  <span className="muted">{new Date(execution.startedAt).toLocaleString()}</span>
                </div>
                <div className="execution-side">
                  <Badge tone={stateTone(execution.state)}>{execution.state}</Badge>
                  <span className="muted">{execution.durationMs} ms</span>
                </div>
              </button>
            ))}
            {!filtered.length && <p className="muted pad">No executions match this filter.</p>}
          </div>

          <div className="execution-detail">
            {!selected ? (
              <EmptyState title="Select an execution" description="Pick a run on the left to inspect its nodes and logs." />
            ) : (
              <>
                <header className="detail-header">
                  <div>
                    <h2>{selected.workflowName}</h2>
                    <p className="muted">
                      {new Date(selected.startedAt).toLocaleString()} · {selected.durationMs} ms
                    </p>
                  </div>
                  <Badge tone={stateTone(selected.state)}>{selected.state}</Badge>
                </header>
                {selected.error && <div className="callout error">{selected.error}</div>}
                <div className="detail-section">
                  <h4>Nodes</h4>
                  <div className="record-list">
                    {selected.nodes.map((record) => (
                      <div key={record.nodeId} className={`record record-${record.status}`}>
                        <div className="record-head">
                          <span className="record-name">{record.nodeId}</span>
                          <Badge tone={record.status === 'succeeded' ? 'success' : record.status === 'failed' ? 'danger' : 'neutral'}>
                            {record.status}
                          </Badge>
                          <span className="muted">{record.durationMs} ms</span>
                        </div>
                        {record.error && <p className="record-error">{record.error}</p>}
                        {Object.keys(record.outputs).length > 0 && (
                          <pre className="record-outputs">{JSON.stringify(record.outputs, null, 2)}</pre>
                        )}
                      </div>
                    ))}
                  </div>
                </div>
                <div className="detail-section">
                  <h4>Logs</h4>
                  <ul className="log-list compact">
                    {selected.logs.map((log, index) => (
                      <li key={index} className={`log log-${log.level}`}>
                        <span className="log-time">{log.time.slice(11, 19)}</span>
                        <span className={`log-level level-${log.level}`}>{log.level}</span>
                        <span className="log-message">{log.message}</span>
                      </li>
                    ))}
                  </ul>
                </div>
              </>
            )}
          </div>
        </div>
      )}
    </div>
  );
}
