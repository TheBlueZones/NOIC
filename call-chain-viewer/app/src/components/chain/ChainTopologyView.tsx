'use client';

import { useMemo } from 'react';
import {
  Background,
  Controls,
  ReactFlow,
  ReactFlowProvider,
  ViewportPortal,
  type Edge,
  type MarkerType,
  type NodeTypes,
} from '@xyflow/react';
import '@xyflow/react/dist/style.css';
import { layoutChainGraph } from '@/lib/chain-layout';
import type {
  ChainInstance,
  ChainInstanceId,
  ChainProjection,
  NormalizedChain,
} from '@/types/chain-workspace';
import {
  ChainTopologyNode,
  type ChainTopologyNodeData,
  type ChainTopologyNodeType,
} from './ChainTopologyNode';

export interface ChainTopologyViewProps {
  model: NormalizedChain;
  projection: ChainProjection;
  selectedInstanceId: string | null;
  onSelect: (instanceId: string) => void;
  onNarrowFilters: () => void;
  onBackToTree: () => void;
}

const NODE_TYPES = { chainTopology: ChainTopologyNode } satisfies NodeTypes;

function topologyKind(instance: ChainInstance): ChainTopologyNodeData['kind'] {
  if (instance.kind === 'entry') return 'entry';
  if (instance.evidence.table.status === 'available') return 'database';
  if (instance.evidence.rpc.status === 'available') return 'rpc';
  return 'method';
}

function terminationFor(
  instance: ChainInstance
): ChainTopologyNodeData['termination'] | undefined {
  const evidence = instance.evidence.termination;
  return evidence.status === 'available' ? evidence.value : undefined;
}

function labelFor(instance: ChainInstance): string {
  return instance.kind === 'entry'
    ? instance.entry.handler
    : instance.node.call || instance.instanceId;
}

function subtitleFor(instance: ChainInstance): string {
  return instance.kind === 'entry'
    ? instance.entry.path
    : instance.node.funcDesc || instance.node.desc || '';
}

function isRpcTarget(
  model: NormalizedChain,
  instanceId: ChainInstanceId
): boolean {
  return (
    model.instancesById.get(instanceId)?.evidence.rpc.status === 'available'
  );
}

export function ChainTopologyView({
  model,
  projection,
  selectedInstanceId,
  onSelect,
  onNarrowFilters,
  onBackToTree,
}: ChainTopologyViewProps) {
  const layout = useMemo(
    () => layoutChainGraph(model, projection),
    [model, projection]
  );
  const rowById = useMemo(
    () => new Map(projection.rows.map((row) => [row.instanceId, row])),
    [projection.rows]
  );
  const nodes = useMemo<ChainTopologyNodeType[]>(
    () =>
      layout.nodes.flatMap((layoutNode) => {
        const instance = model.instancesById.get(layoutNode.id);
        if (!instance) return [];
        return [
          {
            id: layoutNode.id,
            position: { ...layoutNode.position },
            type: 'chainTopology',
            selected: layoutNode.id === selectedInstanceId,
            data: {
              label: labelFor(instance),
              subtitle: subtitleFor(instance),
              project: layoutNode.project,
              kind: topologyKind(instance),
              selected: layoutNode.id === selectedInstanceId,
              ...(rowById.get(layoutNode.id)?.branchLabel
                ? { branchLabel: rowById.get(layoutNode.id)?.branchLabel }
                : {}),
              ...(terminationFor(instance)
                ? { termination: terminationFor(instance) }
                : {}),
            },
          },
        ];
      }),
    [layout.nodes, model, rowById, selectedInstanceId]
  );
  const edges = useMemo<Edge[]>(
    () =>
      layout.edges.map((edge) => {
        const isRpc = isRpcTarget(model, edge.target);
        const isSelectedPath = edge.target === selectedInstanceId;
        const className = [
          isRpc ? 'rpc-edge' : null,
          isSelectedPath ? 'selected-path-edge' : null,
        ]
          .filter(Boolean)
          .join(' ');
        return {
          id: edge.id,
          source: edge.source,
          target: edge.target,
          ...(edge.branchLabel ? { label: edge.branchLabel } : {}),
          markerEnd: { type: 'arrowclosed' as MarkerType },
          ...(className ? { className } : {}),
          ...(isRpc || isSelectedPath
            ? { style: { stroke: 'var(--path)', strokeWidth: 2 } }
            : {}),
        };
      }),
    [layout.edges, model, selectedInstanceId]
  );

  return (
    <div
      role="region"
      aria-label="调用链拓扑"
      className="relative h-full min-h-[520px] w-full"
    >
      <ReactFlowProvider>
        <ReactFlow
          nodes={nodes}
          edges={edges}
          nodeTypes={NODE_TYPES}
          nodesDraggable={false}
          nodesConnectable={false}
          elementsSelectable
          fitView
          minZoom={0.2}
          maxZoom={1.5}
          onNodeClick={(_event, node) => onSelect(node.id)}
        >
          <ViewportPortal>
            {layout.lanes.map((lane) => (
              <div
                key={lane.id}
                data-testid="project-lane"
                data-project={lane.project}
                className="absolute -z-10 rounded-xl border border-[var(--border-subtle)] bg-[var(--surface-muted)]/40 p-2 text-xs text-[var(--muted)]"
                style={{
                  left: lane.minX,
                  top: lane.minY,
                  width: lane.maxX - lane.minX,
                  height: lane.maxY - lane.minY,
                  pointerEvents: 'none',
                }}
              >
                {lane.project}
              </div>
            ))}
          </ViewportPortal>
          <Background gap={24} size={1} />
          <Controls showInteractive={false} />
        </ReactFlow>
      </ReactFlowProvider>
      {layout.limited ? (
        <div
          role="status"
          className="absolute inset-x-3 bottom-3 z-10 flex flex-wrap items-center gap-2 rounded-lg border border-amber-500/30 bg-[var(--panel)]/95 px-3 py-2 text-xs"
        >
          <span>
            已省略 {layout.omittedNodeCount} 个节点、{layout.omittedEdgeCount}{' '}
            条边
          </span>
          <button
            type="button"
            className="rounded border px-2 py-1"
            onClick={onNarrowFilters}
          >
            收窄过滤条件
          </button>
          <button
            type="button"
            className="rounded border px-2 py-1"
            onClick={onBackToTree}
          >
            回到树形视图
          </button>
        </div>
      ) : null}
    </div>
  );
}
