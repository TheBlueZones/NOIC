'use client';
import { useVirtualizer } from '@tanstack/react-virtual';
import {
  forwardRef,
  useEffect,
  useImperativeHandle,
  useMemo,
  useRef,
  useState,
} from 'react';
import type { IDEType } from '@/components/CodeLink';
import type {
  ChainInstanceId,
  ChainProjection,
  NormalizedChain,
} from '@/types/chain-workspace';
import { ChainTreeRow } from './ChainTreeRow';

export interface ChainVisibleRange {
  startIndex: number;
  endIndex: number;
}

export interface ChainTreeViewHandle {
  scrollToInstance: (instanceId: string) => void;
}

export interface ChainTreeViewProps {
  model: NormalizedChain;
  projection: ChainProjection;
  selectedInstanceId: ChainInstanceId | null;
  ide: IDEType;
  query?: string;
  onSelect: (id: ChainInstanceId) => void;
  onExpandedChange: (id: ChainInstanceId, expanded: boolean) => void;
  onVisibleRangeChange: (range: ChainVisibleRange) => void;
}

export const ChainTreeView = forwardRef<
  ChainTreeViewHandle,
  ChainTreeViewProps
>(function ChainTreeView(
  {
    model,
    projection,
    selectedInstanceId,
    query = '',
    onSelect,
    onExpandedChange,
    onVisibleRangeChange,
  },
  ref
) {
  const scrollRef = useRef<HTMLDivElement>(null);
  const visibleRangeListenerRef = useRef(onVisibleRangeChange);
  visibleRangeListenerRef.current = onVisibleRangeChange;
  const rows = projection.rows;
  const indexById = useMemo(
    () => new Map(rows.map((row, index) => [row.instanceId, index])),
    [rows]
  );
  const [activeIndex, setActiveIndex] = useState(() =>
    Math.max(
      0,
      rows.findIndex((row) => row.instanceId === selectedInstanceId)
    )
  );
  useEffect(() => {
    const index = rows.findIndex(
      (row) => row.instanceId === selectedInstanceId
    );
    if (index >= 0) setActiveIndex(index);
  }, [rows, selectedInstanceId]);
  // eslint-disable-next-line react-hooks/incompatible-library -- virtualization owns its imperative measurement cache.
  const virtualizer = useVirtualizer({
    count: rows.length,
    getScrollElement: () => scrollRef.current,
    estimateSize: () => 32,
    overscan: 16,
    getItemKey: (index) => rows[index].instanceId,
    initialRect: { width: 800, height: 720 },
  });
  const virtualItems = virtualizer.getVirtualItems();
  const startIndex = virtualizer.range?.startIndex ?? 0;
  const endIndex = virtualizer.range?.endIndex ?? Math.max(0, rows.length - 1);
  useEffect(() => {
    visibleRangeListenerRef.current({ startIndex, endIndex });
  }, [endIndex, startIndex]);
  useImperativeHandle(
    ref,
    () => ({
      scrollToInstance(instanceId) {
        const index = indexById.get(instanceId);
        if (index !== undefined)
          virtualizer.scrollToIndex(index, { align: 'center' });
      },
    }),
    [indexById, virtualizer]
  );
  const selectAt = (index: number) => {
    const bounded = Math.max(0, Math.min(rows.length - 1, index));
    const row = rows[bounded];
    if (row) {
      setActiveIndex(bounded);
      onSelect(row.instanceId);
      virtualizer.scrollToIndex(bounded);
    }
  };
  const activeId = rows[activeIndex]?.instanceId ?? selectedInstanceId;
  const mountedActiveId = virtualItems.some(
    (virtualItem) => rows[virtualItem.index]?.instanceId === activeId
  )
    ? activeId
    : null;
  return (
    <div
      ref={scrollRef}
      role="tree"
      aria-label="调用链树"
      tabIndex={0}
      aria-activedescendant={
        mountedActiveId ? `chain-treeitem-${mountedActiveId}` : undefined
      }
      className="h-full min-h-[320px] overflow-auto outline-none"
      onKeyDown={(event) => {
        if (!rows.length) return;
        if (event.key === 'ArrowDown') {
          event.preventDefault();
          selectAt(activeIndex + 1);
        } else if (event.key === 'ArrowUp') {
          event.preventDefault();
          selectAt(activeIndex - 1);
        } else if (event.key === 'End') {
          event.preventDefault();
          selectAt(rows.length - 1);
        } else if (event.key === 'Home') {
          event.preventDefault();
          selectAt(0);
        } else if (event.key === 'ArrowRight') {
          event.preventDefault();
          const row = rows[activeIndex];
          if (row?.hasChildren && !row.expanded) {
            onExpandedChange(row.instanceId, true);
          } else {
            const childIndex = rows.findIndex(
              (candidate, index) =>
                index > activeIndex &&
                candidate.displayParentInstanceId === row?.instanceId
            );
            if (childIndex >= 0) selectAt(childIndex);
          }
        } else if (event.key === 'ArrowLeft') {
          event.preventDefault();
          const row = rows[activeIndex];
          if (row?.hasChildren && row.expanded) {
            onExpandedChange(row.instanceId, false);
          } else if (row?.displayParentInstanceId) {
            const parentIndex = indexById.get(row.displayParentInstanceId);
            if (parentIndex !== undefined) selectAt(parentIndex);
          }
        }
      }}
    >
      <div
        className="relative w-full"
        style={{ height: virtualizer.getTotalSize() }}
      >
        {virtualItems.map((virtualItem) => {
          const row = rows[virtualItem.index];
          const instance = model.instancesById.get(row.instanceId);
          return instance ? (
            <ChainTreeRow
              key={row.instanceId}
              instance={instance}
              row={row}
              query={query}
              selected={row.instanceId === selectedInstanceId}
              style={{
                position: 'absolute',
                top: 0,
                left: 0,
                width: '100%',
                height: virtualItem.size,
                transform: `translateY(${virtualItem.start}px)`,
              }}
              onSelect={() => {
                setActiveIndex(virtualItem.index);
                onSelect(row.instanceId);
              }}
              onExpandedChange={(expanded) =>
                onExpandedChange(row.instanceId, expanded)
              }
            />
          ) : null;
        })}
      </div>
    </div>
  );
});
