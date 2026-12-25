'use client';

import { useEffect, useState, type ReactNode } from 'react';
import type { ChainSplitView, ChainView } from '@/lib/chain-url-state';

export type ChainStagePane = 'pseudocode' | 'tree' | 'topology';

/**
 * 读当前真实视口宽度。仅用于 mount 之后的同步与运行期判断；
 * 首帧/SSR 渲染一律用确定性基线 1440（见 useState 初始值），
 * 保证服务端输出与 hydration 一致，mount 后的 effect 再校正为真实宽度。
 */
export function readChainViewportWidth(): number {
  if (typeof window === 'undefined') return 1440;
  return window.innerWidth;
}

export interface ChainStageProps {
  view: ChainView;
  split: ChainSplitView | undefined;
  tree: ReactNode;
  topology: ReactNode;
  pseudocode?: ReactNode;
  /** 伪代码视图首次进入后，其 pane 常驻以保留场景运行与播放状态。 */
  pseudocodeResident?: boolean;
}

const SPLIT_MIN_VIEWPORT_WIDTH = 1280;

export function resolveStageMode(
  view: ChainView,
  split: ChainSplitView | undefined,
  viewportWidth: number
): 'single' | ChainSplitView {
  if (split && viewportWidth >= SPLIT_MIN_VIEWPORT_WIDTH) return split;
  return 'single';
}

function splitPanes(split: ChainSplitView): [ChainStagePane, ChainStagePane] {
  return split === 'pseudocode-tree'
    ? ['pseudocode', 'tree']
    : ['pseudocode', 'topology'];
}

function intendedPanes(view: ChainView, split: ChainSplitView | undefined): Set<ChainStagePane> {
  if (split) return new Set(splitPanes(split));
  return new Set([view]);
}

export function ChainStage({
  view,
  split,
  tree,
  topology,
  pseudocode,
  pseudocodeResident = false,
}: ChainStageProps): React.JSX.Element {
  // 首帧用确定性基线，mount 后由 effect 同步真实视口（见下方 useEffect）。
  const [viewportWidth, setViewportWidth] = useState(1440);
  const [visited, setVisited] = useState<ReadonlySet<ChainStagePane>>(
    () => new Set<ChainStagePane>(['tree'])
  );
  const hasPseudocode = pseudocode !== undefined && pseudocode !== null;
  const effectiveSplit = hasPseudocode ? split : undefined;
  const requested: ChainStagePane[] = Array.from(intendedPanes(view, effectiveSplit));
  let effectiveVisited = visited;
  for (const pane of requested) {
    if (!effectiveVisited.has(pane)) {
      const next = new Set(effectiveVisited);
      for (const candidate of requested) next.add(candidate);
      effectiveVisited = next;
      setVisited(next);
      break;
    }
  }

  useEffect(() => {
    const handleResize = () => setViewportWidth(readChainViewportWidth());
    handleResize();
    window.addEventListener('resize', handleResize);
    return () => window.removeEventListener('resize', handleResize);
  }, []);

  const mode = hasPseudocode
    ? resolveStageMode(view, split, viewportWidth)
    : 'single';
  const active = intendedPanes(view, effectiveSplit);
  // hidden 与 inert 解耦：
  // - 可见性只看布局：split 布局两列并排，single 布局（含 split 窄视口退化）
  //   只显示主视图面板；
  // - 可交互性：split 布局下意图面板（split 声明的两个面板）都可交互；
  //   single 布局下，pseudocodeResident 时意图面板保持可交互（供跨视图
  //   联动选中/播放），否则隐藏的非意图面板 inert。
  const visible =
    mode === 'single' ? intendedPanes(view, undefined) : active;

  const paneNode: Record<ChainStagePane, ReactNode> = {
    pseudocode,
    tree,
    topology,
  };

  const sections = (Object.keys(paneNode) as ChainStagePane[])
    .filter((pane) => {
      if (pane === 'pseudocode' && !hasPseudocode) return false;
      if (pseudocodeResident && pane === view) return true;
      return effectiveVisited.has(pane);
    })
    .map((pane) => {
      const paneActive = active.has(pane);
      const paneVisible = visible.has(pane);
      const paneInert = !paneVisible && (mode === 'single' ? !(pseudocodeResident && paneActive) : true);
      return (
        <section
          key={pane}
          data-testid={`chain-${pane}-surface`}
          data-stage-pane={pane}
          hidden={!paneVisible}
          inert={paneInert ? true : undefined}
          aria-hidden={paneVisible ? undefined : true}
          className="min-h-0 min-w-0"
        >
          {paneNode[pane]}
        </section>
      );
    });

  return (
    <div
      data-chain-stage
      data-stage-mode={mode}
      className={
        mode === 'single'
          ? 'relative h-full min-h-[520px] min-w-0'
          : 'grid h-full min-h-[520px] min-w-0 grid-cols-2 gap-2'
      }
    >
      {sections}
    </div>
  );
}
