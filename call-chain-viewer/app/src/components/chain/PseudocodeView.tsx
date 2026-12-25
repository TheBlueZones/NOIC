'use client';

import { useCallback, useMemo, useRef, useState } from 'react';
import { useVirtualizer } from '@tanstack/react-virtual';
import type { PseudocodeBlock } from '@/lib/code-logic/pseudocode-projection';
import { PseudocodeBlockRow, type ExecutionState } from '@/components/chain/PseudocodeBlock';

export interface PseudocodeViewProps {
  blocks: PseudocodeBlock[];
  selectedBlockId: string | null;
  onSelect: (blockId: string) => void;
  executedStatementIds?: Set<string>;
  playheadStatementId?: string | null;
  playheadCallSiteId?: string | null;
}

const ROW_HEIGHT = 24;

function executionStateFor(
  block: PseudocodeBlock,
  executed: Set<string> | undefined,
  playhead: string | null | undefined,
  executedCallSiteIds: ReadonlySet<string>,
  playheadCallSiteId: string | null | undefined
): ExecutionState {
  if (!executed && !playhead) return 'idle';
  // trace 事件的 statementId 与伪代码语句 id 分属不同命名空间，回放以调用点为锚：
  // 先按语句 id 直接匹配，匹配不上时按调用点匹配。
  if (
    (playhead && block.statementId === playhead) ||
    (playheadCallSiteId && block.callSiteId === playheadCallSiteId)
  ) {
    return 'playhead';
  }
  if (
    (executed && block.statementId && executed.has(block.statementId)) ||
    (block.callSiteId && executedCallSiteIds.has(block.callSiteId))
  ) {
    return 'executed';
  }
  return 'not-executed';
}

export function PseudocodeView({ blocks, selectedBlockId, onSelect, executedStatementIds, playheadStatementId, playheadCallSiteId }: PseudocodeViewProps): React.JSX.Element {
  const parentRef = useRef<HTMLDivElement>(null);
  const [focusIndex, setFocusIndex] = useState(0);
  // trace 事件的 statementId 与伪代码语句 id 分属不同命名空间：回放以调用点匹配。
  // 预取每个调用点对应的本投影语句 id，把无法直接命中 executed 集合的调用点
  // 收集为调用点集合，供执行态映射兜底。
  const statementIdByCallSiteId = useMemo(() => {
    const map = new Map<string, string>();
    for (const block of blocks) {
      if (block.callSiteId && block.statementId && !map.has(block.callSiteId)) {
        map.set(block.callSiteId, block.statementId);
      }
    }
    return map;
  }, [blocks]);
  const executedCallSiteIds = useMemo(() => {
    const set = new Set<string>();
    if (!executedStatementIds) return set;
    for (const [callSiteId, statementId] of statementIdByCallSiteId) {
      if (!executedStatementIds.has(statementId)) continue;
      set.add(callSiteId);
    }
    return set;
  }, [executedStatementIds, statementIdByCallSiteId]);
  // eslint-disable-next-line react-hooks/incompatible-library -- virtualization owns its imperative measurement cache.
  const virtualizer = useVirtualizer({
    count: blocks.length,
    getScrollElement: () => parentRef.current,
    estimateSize: () => ROW_HEIGHT,
    overscan: 12,
    initialRect: { width: 800, height: 720 },
  });

  const handleKeyDown = useCallback((event: React.KeyboardEvent) => {
    if (event.key === 'ArrowDown') {
      event.preventDefault();
      setFocusIndex(index => Math.min(index + 1, blocks.length - 1));
    } else if (event.key === 'ArrowUp') {
      event.preventDefault();
      setFocusIndex(index => Math.max(index - 1, 0));
    } else if (event.key === 'Enter' || event.key === ' ') {
      event.preventDefault();
      const block = blocks[focusIndex];
      if (block) onSelect(block.id);
    }
  }, [blocks, focusIndex, onSelect]);

  const virtualItems = virtualizer.getVirtualItems();
  const rendered = virtualItems.length > 0
    ? virtualItems
    : blocks.slice(0, 60).map((_, index) => ({ index, start: index * ROW_HEIGHT, size: ROW_HEIGHT, key: index, end: (index + 1) * ROW_HEIGHT, lane: 0 }));

  return (
    <div
      ref={parentRef}
      role="listbox"
      aria-label="Pseudocode"
      tabIndex={0}
      onKeyDown={handleKeyDown}
      className="pseudocode-view"
      style={{ overflowY: 'auto', height: '100%', minHeight: 480, position: 'relative' }}
    >
      <div style={{ height: virtualizer.getTotalSize(), position: 'relative' }}>
        {rendered.map(item => {
          const block = blocks[item.index];
          return (
            <div key={block.id} style={{ position: 'absolute', top: item.start, left: 0, right: 0, height: ROW_HEIGHT }}>
              <PseudocodeBlockRow
                block={block}
                selected={selectedBlockId === block.id}
                executionState={executionStateFor(block, executedStatementIds, playheadStatementId, executedCallSiteIds, playheadCallSiteId)}
                onSelect={onSelect}
              />
            </div>
          );
        })}
      </div>
    </div>
  );
}
