'use client';

import {
  useCallback,
  useEffect,
  useState,
  type ReactNode,
  type RefObject,
} from 'react';
import type {
  ChainEvidenceMode,
  ChainSplitView,
  ChainView,
} from '@/lib/chain-url-state';
import { ChainEvidencePanel } from './ChainEvidencePanel';
import { readChainViewportWidth } from './ChainStage';

export type ChainEvidencePresentation = 'pinned' | 'overlay' | 'drawer';

export interface ChainShellLayout {
  evidencePresentation: ChainEvidencePresentation;
  pinnedWidth: 320 | 360 | null;
}

export interface ChainEvidenceUiState {
  mode: ChainEvidenceMode | undefined;
  open: boolean;
}

export type ChainEvidenceAction = 'open' | 'pin' | 'unpin' | 'close';

export interface ChainWorkbenchShellProps {
  header: ReactNode;
  children: ReactNode;
  evidence: ReactNode;
  view: ChainView;
  split?: ChainSplitView | undefined;
  evidenceMode: ChainEvidenceMode | undefined;
  evidenceOpen: boolean;
  evidenceTriggerRef: RefObject<HTMLButtonElement | null>;
  evidenceRegionRef: RefObject<HTMLDivElement | null>;
  onEvidenceStateChange: (state: ChainEvidenceUiState) => void;
}

export function reduceChainEvidenceState(
  view: ChainView,
  state: ChainEvidenceUiState,
  action: ChainEvidenceAction
): ChainEvidenceUiState {
  if (action === 'open') {
    return (view === 'tree' || view === 'pseudocode') && state.mode === 'pinned'
      ? { mode: 'pinned', open: false }
      : { mode: state.mode, open: true };
  }
  if (action === 'pin') return { mode: 'pinned', open: false };
  if (action === 'unpin') return { mode: undefined, open: false };
  if (state.mode === 'pinned') {
    return view === 'tree' || view === 'pseudocode'
      ? { mode: undefined, open: false }
      : { mode: 'pinned', open: false };
  }
  return { mode: state.mode, open: false };
}

export function resolveChainShellLayout(
  view: ChainView,
  evidence: ChainEvidenceMode | undefined,
  viewportWidth: number,
  split?: ChainSplitView | undefined
): ChainShellLayout {
  if (split) {
    return viewportWidth < 960
      ? { evidencePresentation: 'drawer', pinnedWidth: null }
      : { evidencePresentation: 'overlay', pinnedWidth: null };
  }
  if ((view === 'tree' || view === 'pseudocode') && evidence === 'pinned' && viewportWidth >= 1440) {
    return { evidencePresentation: 'pinned', pinnedWidth: 360 };
  }
  if ((view === 'tree' || view === 'pseudocode') && evidence === 'pinned' && viewportWidth >= 1280) {
    return { evidencePresentation: 'pinned', pinnedWidth: 320 };
  }
  return viewportWidth < 960
    ? { evidencePresentation: 'drawer', pinnedWidth: null }
    : { evidencePresentation: 'overlay', pinnedWidth: null };
}

export function ChainWorkbenchShell({
  header,
  children,
  evidence,
  view,
  split,
  evidenceMode,
  evidenceOpen,
  evidenceTriggerRef,
  evidenceRegionRef,
  onEvidenceStateChange,
}: ChainWorkbenchShellProps) {
  // 首帧/SSR 用确定性基线，mount 后由 effect 同步真实视口。
  const [viewportWidth, setViewportWidth] = useState(1440);

  useEffect(() => {
    const handleResize = () => setViewportWidth(readChainViewportWidth());
    handleResize();
    window.addEventListener('resize', handleResize);
    return () => window.removeEventListener('resize', handleResize);
  }, []);

  const layout = resolveChainShellLayout(view, evidenceMode, viewportWidth, split);
  const responsivePinned =
    (view === 'tree' || view === 'pseudocode') &&
    evidenceMode === 'pinned' &&
    !split;
  const evidenceVisible =
    layout.evidencePresentation === 'pinned' ||
    evidenceOpen ||
    responsivePinned;
  const modalVisible =
    evidenceVisible && layout.evidencePresentation !== 'pinned';
  const applyEvidenceAction = useCallback(
    (action: ChainEvidenceAction) => {
      onEvidenceStateChange(
        reduceChainEvidenceState(
          view,
          { mode: evidenceMode, open: evidenceOpen },
          action
        )
      );
    }, [evidenceMode, evidenceOpen, onEvidenceStateChange, view]
  );

  return (
    <div
      data-chain-workbench
      data-view={view}
      data-split={split ?? undefined}
      data-evidence-presentation={layout.evidencePresentation}
      data-evidence-width={layout.pinnedWidth ?? undefined}
      className="chain-workbench relative grid h-full min-h-0 w-full bg-[var(--canvas)]"
    >
      <div
        data-chain-workbench-region="header"
        inert={modalVisible ? true : undefined}
        className="chain-workbench__header"
      >
        {header}
      </div>
      <main
        aria-label="调用链主工作区"
        data-chain-workbench-region="main"
        inert={modalVisible ? true : undefined}
        className="chain-mode-surface min-h-0 min-w-0 overflow-auto bg-[var(--canvas)] text-[var(--text)]"
      >
        {children}
      </main>
      <ChainEvidencePanel
        presentation={layout.evidencePresentation}
        visible={evidenceVisible}
        view={view}
        evidenceMode={evidenceMode}
        triggerRef={evidenceTriggerRef}
        regionRef={evidenceRegionRef}
        onAction={applyEvidenceAction}
      >
        {evidence}
      </ChainEvidencePanel>
    </div>
  );
}
