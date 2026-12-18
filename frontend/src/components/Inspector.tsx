import React, { useEffect, useState } from 'react';
import { definitionFor, CATEGORY_LABELS } from '../nodeLibrary';
import type { NodeInstance, ValidationIssue, Workflow } from '../types';
import { Badge, Button, Field } from '../ui';

interface InspectorProps {
  workflow: Workflow;
  selectedNode: NodeInstance | null;
  issues: ValidationIssue[];
  onChangeNode: (id: string, patch: Partial<NodeInstance>) => void;
  onChangeConfig: (id: string, key: string, value: unknown) => void;
  onDeleteNode: (id: string) => void;
  onDuplicateNode: (id: string) => void;
  onUpdateWorkflow: (patch: Partial<Workflow>) => void;
  onSelectNode: (id: string | null) => void;
}

function JsonField({
  value,
  placeholder,
  onChange,
}: {
  value: unknown;
  placeholder?: string;
  onChange: (value: unknown) => void;
}) {
  const [text, setText] = useState(value === undefined ? '' : JSON.stringify(value, null, 2));
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    setText(value === undefined ? '' : JSON.stringify(value, null, 2));
    setError(null);
  }, [value]);

  const commit = (next: string) => {
    setText(next);
    if (next.trim() === '') {
      setError(null);
      onChange(undefined);
      return;
    }
    try {
      onChange(JSON.parse(next));
      setError(null);
    } catch {
      setError('Invalid JSON');
    }
  };

  return (
    <>
      <textarea
        className={`input code ${error ? 'invalid' : ''}`}
        rows={4}
        value={text}
        placeholder={placeholder}
        onChange={(event) => commit(event.target.value)}
      />
      {error && <span className="field-error">{error}</span>}
    </>
  );
}

export function Inspector({
  workflow,
  selectedNode,
  issues,
  onChangeNode,
  onChangeConfig,
  onDeleteNode,
  onDuplicateNode,
  onUpdateWorkflow,
  onSelectNode,
}: InspectorProps) {
  const definition = selectedNode ? definitionFor(selectedNode.nodeType) : undefined;
  const nodeIssues = selectedNode ? issues.filter((issue) => issue.nodeId === selectedNode.id) : [];

  return (
    <aside className="inspector">
      {selectedNode && definition ? (
        <>
          <header className="inspector-header">
            <div>
              <Badge tone="category">{CATEGORY_LABELS[definition.category]}</Badge>
              <h3>{definition.name}</h3>
              <p>{definition.description}</p>
            </div>
            <div className="inspector-actions">
              <Button size="sm" variant="ghost" onClick={() => onDuplicateNode(selectedNode.id)} title="Duplicate (Ctrl+D)">
                ⧉
              </Button>
              <Button size="sm" variant="danger" onClick={() => onDeleteNode(selectedNode.id)} title="Delete (Del)">
                ⌫
              </Button>
            </div>
          </header>

          <div className="inspector-body">
            <section>
              <h4>Identity</h4>
              <Field label="Label">
                <input
                  className="input"
                  value={selectedNode.label}
                  onChange={(event) => onChangeNode(selectedNode.id, { label: event.target.value })}
                />
              </Field>
              <div className="meta-row">
                <span className="meta-key">Type</span>
                <code>{selectedNode.nodeType}</code>
              </div>
              <div className="meta-row">
                <span className="meta-key">Node id</span>
                <code className="truncate">{selectedNode.id}</code>
              </div>
            </section>

            <section>
              <h4>Configuration</h4>
              {(definition.configSchema.fields ?? []).length === 0 && (
                <p className="muted">This node has no configuration.</p>
              )}
              {(definition.configSchema.fields ?? []).map((field) => {
                const value = selectedNode.config[field.key];
                const required = (definition.configSchema.required ?? []).includes(field.key);
                return (
                  <Field key={field.key} label={`${field.label}${required ? ' *' : ''}`}>
                    {field.type === 'select' ? (
                      <select
                        className="input"
                        value={typeof value === 'string' ? value : ''}
                        onChange={(event) => onChangeConfig(selectedNode.id, field.key, event.target.value)}
                      >
                        <option value="">(default)</option>
                        {(field.options ?? []).map((option) => (
                          <option key={option} value={option}>
                            {option}
                          </option>
                        ))}
                      </select>
                    ) : field.type === 'json' ? (
                      <JsonField
                        value={value}
                        placeholder={field.placeholder}
                        onChange={(next) => onChangeConfig(selectedNode.id, field.key, next)}
                      />
                    ) : field.type === 'code' ? (
                      <textarea
                        className="input code"
                        rows={8}
                        spellCheck={false}
                        value={value === undefined ? '' : String(value)}
                        placeholder={field.placeholder}
                        onChange={(event) => onChangeConfig(selectedNode.id, field.key, event.target.value)}
                      />
                    ) : field.type === 'boolean' ? (
                      <input
                        type="checkbox"
                        checked={Boolean(value)}
                        onChange={(event) => onChangeConfig(selectedNode.id, field.key, event.target.checked)}
                      />
                    ) : field.type === 'number' ? (
                      <input
                        className="input"
                        type="number"
                        value={value === undefined || value === '' ? '' : Number(value)}
                        onChange={(event) =>
                          onChangeConfig(
                            selectedNode.id,
                            field.key,
                            event.target.value === '' ? undefined : Number(event.target.value),
                          )
                        }
                      />
                    ) : (
                      <input
                        className="input"
                        value={value === undefined ? '' : String(value)}
                        placeholder={field.placeholder}
                        onChange={(event) => onChangeConfig(selectedNode.id, field.key, event.target.value)}
                      />
                    )}
                  </Field>
                );
              })}
            </section>

            <section>
              <h4>Ports</h4>
              <div className="port-list">
                {definition.inputs.map((port) => (
                  <div key={port.id} className="port-list-item">
                    <span className="port-kind">in</span>
                    <span>{port.name}</span>
                    <Badge tone="type">{port.dataType}</Badge>
                  </div>
                ))}
                {definition.outputs.map((port) => (
                  <div key={port.id} className="port-list-item">
                    <span className="port-kind out">out</span>
                    <span>{port.name}</span>
                    <Badge tone="type">{port.dataType}</Badge>
                  </div>
                ))}
              </div>
            </section>

            {nodeIssues.length > 0 && (
              <section>
                <h4>Issues</h4>
                <ul className="issue-list">
                  {nodeIssues.map((issue, index) => (
                    <li key={index} className={`issue issue-${issue.severity}`}>
                      <span className="issue-code">{issue.code}</span>
                      {issue.message}
                    </li>
                  ))}
                </ul>
              </section>
            )}
          </div>
        </>
      ) : (
        <>
          <header className="inspector-header">
            <div>
              <Badge tone="category">Workflow</Badge>
              <h3>{workflow.name}</h3>
              <p>Select a node on the canvas to configure it.</p>
            </div>
          </header>
          <div className="inspector-body">
            <section>
              <h4>Workflow</h4>
              <Field label="Name">
                <input
                  className="input"
                  value={workflow.name}
                  onChange={(event) => onUpdateWorkflow({ name: event.target.value })}
                />
              </Field>
              <Field label="Description">
                <textarea
                  className="input"
                  rows={3}
                  value={workflow.description}
                  onChange={(event) => onUpdateWorkflow({ description: event.target.value })}
                />
              </Field>
              <Field label="Tags" hint="Comma separated">
                <input
                  className="input"
                  value={workflow.metadata.tags.join(', ')}
                  onChange={(event) =>
                    onUpdateWorkflow({
                      metadata: {
                        ...workflow.metadata,
                        tags: event.target.value
                          .split(',')
                          .map((tag) => tag.trim())
                          .filter(Boolean),
                      },
                    })
                  }
                />
              </Field>
              <div className="meta-row">
                <span className="meta-key">Schema</span>
                <code>v{workflow.schemaVersion}</code>
              </div>
              <div className="meta-row">
                <span className="meta-key">Nodes</span>
                <code>{workflow.nodes.length}</code>
              </div>
              <div className="meta-row">
                <span className="meta-key">Edges</span>
                <code>{workflow.edges.length}</code>
              </div>
            </section>

            <section>
              <h4>Validation</h4>
              {issues.length === 0 ? (
                <p className="muted">No issues found. The workflow is ready to run.</p>
              ) : (
                <ul className="issue-list">
                  {issues.map((issue, index) => (
                    <li
                      key={index}
                      className={`issue issue-${issue.severity} ${issue.nodeId ? 'clickable' : ''}`}
                      onClick={() => issue.nodeId && onSelectNode(issue.nodeId)}
                    >
                      <span className="issue-code">{issue.code}</span>
                      {issue.message}
                    </li>
                  ))}
                </ul>
              )}
            </section>
          </div>
        </>
      )}
    </aside>
  );
}
