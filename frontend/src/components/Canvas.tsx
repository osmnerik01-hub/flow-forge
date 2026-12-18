import React, { useCallback, useMemo, useRef, useState } from 'react';
import { definitionFor } from '../nodeLibrary';
import type { Edge, NodeInstance, NodeStatus, Position, ValidationIssue, Workflow } from '../types';

const NODE_WIDTH = 224;
const HEADER = 46;
const PORT_ROW = 22;
const PADDING = 16;

const nodeHeight = (node: NodeInstance): number => {
  const def = definitionFor(node.nodeType);
  const rows = Math.max(def?.inputs.length ?? 0, def?.outputs.length ?? 0);
  return HEADER + rows * PORT_ROW + PADDING;
};

const portY = (index: number): number => HEADER + 11 + index * PORT_ROW;

const portPosition = (node: NodeInstance, portId: string, kind: 'input' | 'output'): Position => {
  const def = definitionFor(node.nodeType);
  const ports = kind === 'input' ? def?.inputs ?? [] : def?.outputs ?? [];
  const index = ports.findIndex((port) => port.id === portId);
  return {
    x: node.position.x + (kind === 'input' ? 0 : NODE_WIDTH),
    y: node.position.y + portY(Math.max(0, index)),
  };
};

const bezier = (from: Position, to: Position): string => {
  const dx = Math.max(40, Math.abs(to.x - from.x) * 0.5);
  return `M ${from.x} ${from.y} C ${from.x + dx} ${from.y}, ${to.x - dx} ${to.y}, ${to.x} ${to.y}`;
};

const CATEGORY_COLOR: Record<string, string> = {
  trigger: '#f59e0b',
  data: '#38bdf8',
  logic: '#a78bfa',
  file: '#34d399',
  utility: '#f472b6',
  http: '#f97316',
  database: '#22d3ee',
  script: '#eab308',
  plugin: '#94a3b8',
};

const DATA_TYPE_COLOR: Record<string, string> = {
  any: '#94a3b8',
  json: '#38bdf8',
  string: '#34d399',
  number: '#f472b6',
  boolean: '#f59e0b',
  object: '#a78bfa',
  array: '#22d3ee',
};

interface CanvasProps {
  workflow: Workflow;
  selectedNodeId: string | null;
  selectedEdgeId: string | null;
  statuses: Record<string, NodeStatus>;
  issues: ValidationIssue[];
  onSelectNode: (id: string | null) => void;
  onSelectEdge: (id: string | null) => void;
  onMoveNode: (id: string, position: Position) => void;
  onConnect: (edge: Omit<Edge, 'id'>) => void;
  onDropNode: (typeId: string, position: Position) => void;
  onDeleteEdge: (id: string) => void;
}

export function Canvas({
  workflow,
  selectedNodeId,
  selectedEdgeId,
  statuses,
  issues,
  onSelectNode,
  onSelectEdge,
  onMoveNode,
  onConnect,
  onDropNode,
  onDeleteEdge,
}: CanvasProps) {
  const containerRef = useRef<HTMLDivElement>(null);
  const [viewport, setViewport] = useState({ x: 40, y: 20, zoom: 0.9 });
  const [dragging, setDragging] = useState<{ nodeId: string; offset: Position } | null>(null);
  const [panning, setPanning] = useState<{ start: Position; origin: Position } | null>(null);
  const [connecting, setConnecting] = useState<{ nodeId: string; portId: string } | null>(null);
  const [mouse, setMouse] = useState<Position>({ x: 0, y: 0 });

  const issueNodes = useMemo(() => {
    const map = new Map<string, ValidationIssue[]>();
    for (const issue of issues) {
      if (!issue.nodeId) continue;
      map.set(issue.nodeId, [...(map.get(issue.nodeId) ?? []), issue]);
    }
    return map;
  }, [issues]);

  const toWorld = useCallback(
    (clientX: number, clientY: number): Position => {
      const rect = containerRef.current?.getBoundingClientRect();
      if (!rect) return { x: 0, y: 0 };
      return {
        x: (clientX - rect.left - viewport.x) / viewport.zoom,
        y: (clientY - rect.top - viewport.y) / viewport.zoom,
      };
    },
    [viewport],
  );

  const handlePointerMove = (event: React.PointerEvent) => {
    const world = toWorld(event.clientX, event.clientY);
    setMouse(world);
    if (dragging) {
      onMoveNode(dragging.nodeId, {
        x: Math.round(world.x - dragging.offset.x),
        y: Math.round(world.y - dragging.offset.y),
      });
    } else if (panning) {
      setViewport((current) => ({
        ...current,
        x: panning.origin.x + (event.clientX - panning.start.x),
        y: panning.origin.y + (event.clientY - panning.start.y),
      }));
    }
  };

  const handleNodePointerDown = (event: React.PointerEvent, node: NodeInstance) => {
    event.stopPropagation();
    onSelectNode(node.id);
    onSelectEdge(null);
    const world = toWorld(event.clientX, event.clientY);
    setDragging({
      nodeId: node.id,
      offset: { x: world.x - node.position.x, y: world.y - node.position.y },
    });
    (event.target as HTMLElement).setPointerCapture?.(event.pointerId);
  };

  const handleBackgroundPointerDown = (event: React.PointerEvent) => {
    if (event.target !== event.currentTarget && (event.target as HTMLElement).closest('.canvas-viewport')) return;
    onSelectNode(null);
    onSelectEdge(null);
    setConnecting(null);
    setPanning({ start: { x: event.clientX, y: event.clientY }, origin: { x: viewport.x, y: viewport.y } });
  };

  const handlePortClick = (event: React.MouseEvent, node: NodeInstance, portId: string, kind: 'input' | 'output') => {
    event.stopPropagation();
    if (kind === 'output') {
      setConnecting({ nodeId: node.id, portId });
      return;
    }
    if (connecting && connecting.nodeId !== node.id) {
      onConnect({
        source: connecting.nodeId,
        sourcePort: connecting.portId,
        target: node.id,
        targetPort: portId,
      });
      setConnecting(null);
    }
  };

  const handleWheel = (event: React.WheelEvent) => {
    event.preventDefault();
    const rect = containerRef.current?.getBoundingClientRect();
    if (!rect) return;
    const factor = event.deltaY < 0 ? 1.1 : 0.9;
    setViewport((current) => {
      const zoom = Math.min(1.8, Math.max(0.35, current.zoom * factor));
      const px = event.clientX - rect.left;
      const py = event.clientY - rect.top;
      return {
        zoom,
        x: px - ((px - current.x) / current.zoom) * zoom,
        y: py - ((py - current.y) / current.zoom) * zoom,
      };
    });
  };

  const handleDrop = (event: React.DragEvent) => {
    event.preventDefault();
    const typeId = event.dataTransfer.getData('application/flowforge-node');
    if (!typeId) return;
    const world = toWorld(event.clientX, event.clientY);
    onDropNode(typeId, { x: Math.round(world.x - NODE_WIDTH / 2), y: Math.round(world.y - HEADER / 2) });
  };

  const connectingFrom = connecting
    ? (() => {
        const node = workflow.nodes.find((n) => n.id === connecting.nodeId);
        return node ? portPosition(node, connecting.portId, 'output') : null;
      })()
    : null;

  return (
    <div
      className="canvas"
      ref={containerRef}
      onPointerMove={handlePointerMove}
      onPointerUp={() => {
        setDragging(null);
        setPanning(null);
      }}
      onPointerDown={handleBackgroundPointerDown}
      onWheel={handleWheel}
      onDragOver={(event) => event.preventDefault()}
      onDrop={handleDrop}
    >
      <div
        className="canvas-viewport"
        style={{ transform: `translate(${viewport.x}px, ${viewport.y}px) scale(${viewport.zoom})` }}
      >
        <svg className="edge-layer">
          {workflow.edges.map((edge) => {
            const source = workflow.nodes.find((n) => n.id === edge.source);
            const target = workflow.nodes.find((n) => n.id === edge.target);
            if (!source || !target) return null;
            const from = portPosition(source, edge.sourcePort, 'output');
            const to = portPosition(target, edge.targetPort, 'input');
            return (
              <g key={edge.id} className={`edge ${selectedEdgeId === edge.id ? 'selected' : ''}`}>
                <path d={bezier(from, to)} className="edge-hit" onClick={() => onSelectEdge(edge.id)} />
                <path d={bezier(from, to)} className="edge-line" />
                <path
                  d={bezier(from, to)}
                  className="edge-arrow"
                  markerEnd="url(#arrow)"
                  onClick={() => onSelectEdge(edge.id)}
                />
                {selectedEdgeId === edge.id && (
                  <g transform={`translate(${(from.x + to.x) / 2}, ${(from.y + to.y) / 2})`}>
                    <circle r="11" className="edge-delete" onClick={() => onDeleteEdge(edge.id)} />
                    <text textAnchor="middle" dy="4" className="edge-delete-text">
                      ×
                    </text>
                  </g>
                )}
              </g>
            );
          })}
          {connectingFrom && (
            <path d={bezier(connectingFrom, mouse)} className="edge-line connecting" />
          )}
          <defs>
            <marker id="arrow" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="6" markerHeight="6" orient="auto-start-reverse">
              <path d="M 0 0 L 10 5 L 0 10 z" className="arrow-head" />
            </marker>
          </defs>
        </svg>

        {workflow.nodes.map((node) => {
          const def = definitionFor(node.nodeType);
          const rows = Math.max(def?.inputs.length ?? 0, def?.outputs.length ?? 0);
          const nodeIssues = issueNodes.get(node.id) ?? [];
          const hasError = nodeIssues.some((issue) => issue.severity === 'error');
          const status = statuses[node.id];
          return (
            <div
              key={node.id}
              className={`node-card ${selectedNodeId === node.id ? 'selected' : ''} ${hasError ? 'invalid' : ''} ${status ? `node-${status}` : ''}`}
              style={{ left: node.position.x, top: node.position.y, width: NODE_WIDTH, minHeight: HEADER + rows * PORT_ROW + PADDING }}
              onPointerDown={(event) => handleNodePointerDown(event, node)}
            >
              <div className="node-header">
                <span
                  className="node-category-dot"
                  style={{ background: CATEGORY_COLOR[def?.category ?? 'utility'] }}
                />
                <div className="node-title">
                  <span className="node-label">{node.label}</span>
                  <span className="node-type">{def?.name ?? node.nodeType}</span>
                </div>
                {status && <span className={`node-status status-${status}`}>{status}</span>}
              </div>
              <div className="node-ports">
                {Array.from({ length: rows }).map((_, index) => {
                  const inputPort = def?.inputs[index];
                  const outputPort = def?.outputs[index];
                  return (
                    <div className="port-row" key={index}>
                      <div className="port port-input">
                        {inputPort && (
                          <>
                            <span
                              className="port-dot"
                              style={{ background: DATA_TYPE_COLOR[inputPort.dataType] }}
                              title={`${inputPort.name} (${inputPort.dataType})`}
                              onClick={(event) => handlePortClick(event, node, inputPort.id, 'input')}
                            />
                            <span className="port-name">{inputPort.name}</span>
                          </>
                        )}
                      </div>
                      <div className="port port-output">
                        {outputPort && (
                          <>
                            <span className="port-name">{outputPort.name}</span>
                            <span
                              className="port-dot"
                              style={{ background: DATA_TYPE_COLOR[outputPort.dataType] }}
                              title={`${outputPort.name} (${outputPort.dataType})`}
                              onClick={(event) => handlePortClick(event, node, outputPort.id, 'output')}
                            />
                          </>
                        )}
                      </div>
                    </div>
                  );
                })}
              </div>
              {hasError && <div className="node-error-dot" title={nodeIssues.map((i) => i.message).join('\n')} />}
            </div>
          );
        })}
      </div>

      <div className="canvas-controls">
        <button className="icon-btn" onClick={() => setViewport((v) => ({ ...v, zoom: Math.min(1.8, v.zoom * 1.15) }))} title="Zoom in">
          +
        </button>
        <button className="icon-btn" onClick={() => setViewport((v) => ({ ...v, zoom: Math.max(0.35, v.zoom / 1.15) }))} title="Zoom out">
          −
        </button>
        <button className="icon-btn" onClick={() => setViewport({ x: 40, y: 20, zoom: 0.9 })} title="Reset view">
          ⤾
        </button>
      </div>
      <div className="canvas-hint">
        Drag to pan · Scroll to zoom · Click an output port then an input port to connect
      </div>
    </div>
  );
}
