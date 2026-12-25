'use client';

import { Handle, Position, type Node, type NodeProps } from '@xyflow/react';

export interface ChainTopologyNodeData extends Record<string, unknown> {
  label: string;
  subtitle: string;
  project: string;
  kind: 'entry' | 'method' | 'rpc' | 'database';
  selected: boolean;
  branchLabel?: string;
  termination?: 'cycle' | 'truncated';
}

export type ChainTopologyNodeType = Node<
  ChainTopologyNodeData,
  'chainTopology'
>;

const TOPOLOGY_KIND_LABEL = {
  entry: 'API',
  method: 'DOMAIN',
  database: 'DATA',
  rpc: 'EXTERNAL',
} as const;

function kindLabel(kind: ChainTopologyNodeData['kind']): string {
  return TOPOLOGY_KIND_LABEL[kind];
}

export function ChainTopologyNode({ data }: NodeProps<ChainTopologyNodeType>) {
  return (
    <div className="relative w-[220px]">
      <Handle
        type="target"
        position={Position.Left}
        isConnectable={false}
        className="!h-1 !w-1 !border-0 !bg-transparent"
      />
      <button
        type="button"
        aria-label={data.label}
        aria-current={data.selected ? 'true' : undefined}
        data-topology-kind={data.kind}
        data-selected-path={data.selected || undefined}
        data-termination={data.termination}
        className={`nodrag relative w-full rounded-lg border p-3 text-left text-xs${data.selected ? ' border-[var(--border)] bg-[var(--accent-soft)]' : ' border-[var(--border)] bg-[var(--panel)]'}`}
      >
        {data.selected ? (
          <span
            aria-hidden="true"
            data-selected-path
            className="absolute inset-y-3 left-0 w-0.5 bg-[var(--path)]"
          />
        ) : null}
        <span className="flex items-center justify-between gap-2">
          <span
            className={`rounded bg-[var(--surface-muted)] px-1.5 py-0.5 font-medium${data.kind === 'database' ? ' text-[var(--evidence)]' : data.kind === 'rpc' ? ' text-[var(--path)]' : ''}`}
          >
            {kindLabel(data.kind)}
          </span>
          <span data-technical className="truncate text-[var(--muted)]">
            {data.project}
          </span>
        </span>
        <span
          data-technical
          className="mt-2 block break-words font-medium text-[var(--foreground)]"
        >
          {data.label}
        </span>
        {data.subtitle ? (
          <span className="mt-1 block line-clamp-2 text-[var(--muted)]">
            {data.subtitle}
          </span>
        ) : null}
        {data.branchLabel ? (
          <span className="mt-2 block text-[var(--accent)]">
            {data.branchLabel}
          </span>
        ) : null}
        {data.termination ? (
          <span
            data-termination-badge={data.termination}
            className="mt-2 inline-flex rounded border border-[var(--risk)]/40 bg-[var(--surface-muted)] px-1.5 py-0.5 font-medium text-[var(--risk)]"
          >
            {data.termination === 'cycle' ? '循环' : '截断'}
          </span>
        ) : null}
        {data.selected ? (
          <span className="mt-2 block font-medium text-[var(--path)]">
            当前路径
          </span>
        ) : null}
      </button>
      <Handle
        type="source"
        position={Position.Right}
        isConnectable={false}
        className="!h-1 !w-1 !border-0 !bg-transparent"
      />
    </div>
  );
}
