'use client';
import type { CSSProperties } from 'react';
import type {
  ChainInstance,
  ChainProjectionRow,
} from '@/types/chain-workspace';
import { HighlightText } from './chain-copy';

export function ChainTreeRow({
  instance,
  row,
  query,
  selected,
  style,
  onSelect,
  onExpandedChange,
}: {
  instance: ChainInstance;
  row: ChainProjectionRow;
  query: string;
  selected: boolean;
  style?: CSSProperties;
  onSelect: () => void;
  onExpandedChange: (expanded: boolean) => void;
}) {
  const label =
    instance.kind === 'entry'
      ? instance.entry.handler
      : instance.node.call || instance.node.fullMethod || instance.instanceId;
  const kind =
    instance.kind === 'entry'
      ? 'entry'
      : instance.evidence.table.status === 'available'
        ? 'database'
        : instance.evidence.rpc.status === 'available'
          ? 'rpc'
          : 'method';
  const terminationEvidence = instance.evidence.termination;
  const termination =
    terminationEvidence.status === 'available'
      ? terminationEvidence.value
      : null;
  const marker = termination
    ? 'risk'
    : kind === 'database'
      ? 'evidence'
      : kind === 'rpc'
        ? 'path'
        : 'neutral';
  return (
    <div
      id={`chain-treeitem-${instance.instanceId}`}
      role="treeitem"
      aria-level={row.displayDepth + 1}
      aria-selected={selected}
      aria-expanded={row.hasChildren ? row.expanded : undefined}
      data-node-kind={kind}
      data-depth={row.displayDepth}
      data-selected={selected || undefined}
      data-trace-segment={selected ? 'current' : undefined}
      className={`chain-tree-row relative flex h-8 min-h-8 items-center gap-2 overflow-hidden whitespace-nowrap border-0 px-3 text-sm${row.hasChildren ? ' chain-tree-row--branch' : ''}${selected ? ' chain-tree-row--selected' : ''}`}
      style={{
        ...style,
        paddingLeft: 12 + row.displayDepth * 16,
        borderBottom: 0,
      }}
      onClick={onSelect}
    >
      {row.displayDepth > 0 ? (
        <>
          <span
            aria-hidden="true"
            data-trace-rail
            className="chain-tree-row__rail"
            style={{ left: 12 + (row.displayDepth - 1) * 16 }}
          />
          <span
            aria-hidden="true"
            data-trace-elbow
            className="chain-tree-row__elbow pointer-events-none absolute top-1/2 h-2 w-2 -translate-y-1/2 border-b border-l border-current"
            style={{ left: 12 + (row.displayDepth - 1) * 16 }}
          />
        </>
      ) : null}
      {selected ? (
        <span
          aria-hidden="true"
          data-trace-current-segment
          className="chain-tree-row__current-segment absolute left-0 h-2 w-0.5 bg-[var(--path)]"
        />
      ) : null}
      <span
        aria-hidden="true"
        data-trace-marker={marker}
        className="chain-tree-row__marker h-2 w-2 shrink-0 rounded-full border border-current"
      />
      {row.hasChildren ? (
        <button
          type="button"
          aria-label={`${row.expanded ? '折叠' : '展开'} ${label}`}
          className="chain-tree-row__toggle h-6 w-6 shrink-0 rounded"
          onClick={(event) => {
            event.stopPropagation();
            onExpandedChange(!row.expanded);
          }}
        >
          <span aria-hidden="true">{row.expanded ? '▾' : '▸'}</span>
        </button>
      ) : (
        <span aria-hidden="true" className="h-6 w-6 shrink-0" />
      )}
      <span className="chain-tree-row__kind w-5 shrink-0 text-[10px]">
        {kind === 'database'
          ? 'DB'
          : kind === 'rpc'
            ? 'RPC'
            : kind === 'entry'
              ? 'IN'
              : '·'}
      </span>
      <span
        className="chain-tree-row__label min-w-0 flex-1 truncate"
        title={label}
      >
        <HighlightText text={label} keyword={query} />
        {row.branchLabel ? (
          <span className="chain-tree-row__branch ml-2 text-xs">
            {row.branchLabel}
          </span>
        ) : null}
        {row.matched ? (
          <span className="chain-tree-row__match ml-2 text-[10px]">
            搜索命中
          </span>
        ) : null}
      </span>
      {termination ? (
        <span className="chain-tree-row__termination shrink-0 text-[10px]">
          {termination === 'cycle' ? '循环' : '截断'}
        </span>
      ) : null}
      {selected ? (
        <span className="chain-tree-row__selected-label shrink-0 px-1 py-0.5 text-[10px] font-medium">
          当前节点
        </span>
      ) : null}
    </div>
  );
}
