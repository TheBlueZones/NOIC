'use client';

import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { loadConfiguredIDE, type IDEType } from '@/components/CodeLink';
import { CopyToastProvider, useCopyToast } from '@/components/CopyToast';
import {
  EvidenceInspector,
  type EvidenceInspectorTab,
} from '@/components/workbench/EvidenceInspector';
import { useFavorites } from '@/hooks/useFavorites';
import {
  type ChainEvidenceMode,
  type ChainUrlPatch,
  type ChainUrlState,
  type ChainView,
} from '@/lib/chain-url-state';
import { resolveChainSelection } from '@/lib/chain-model';
import { buildFavoriteId } from '@/lib/favorite-id';
import { VALID_TAGS } from '@/lib/tag-utils';
import { projectPseudocode } from '@/lib/code-logic/pseudocode-projection';
import { useScenarioSession } from '@/hooks/useScenarioSession';
import type { ChainInstance } from '@/types/chain-workspace';
import type { CallChainDoc } from '@/types/dsl';
import type { AnalysisSnapshot, BehaviorModel, Scenario } from '@/types/code-logic';
import { ChainCommandBar } from './ChainCommandBar';
import { ChainEvidenceContent } from './ChainEvidenceContent';
import { ChainFilterPopover } from './ChainFilterPopover';
import { ChainStage, readChainViewportWidth, resolveStageMode } from './ChainStage';
import {
  ChainTreeView,
  type ChainTreeViewHandle,
  type ChainVisibleRange,
} from './ChainTreeView';
import { ChainTopologyView } from './ChainTopologyView';
import { PseudocodeView } from './PseudocodeView';
import { ScenarioControls } from './ScenarioControls';
import {
  ChainWorkbenchShell,
  reduceChainEvidenceState,
  type ChainEvidenceAction,
  type ChainEvidenceUiState,
} from './ChainWorkbenchShell';
import {
  ChainYamlDrawer,
  copyChainYaml,
  downloadChainYaml,
} from './ChainYamlDrawer';
import { EvidenceRibbon } from './EvidenceRibbon';
import { TraceMinimap } from './TraceMinimap';
import { useCopyToClipboard } from './chain-copy';
import { useChainWorkspaceController } from './useChainWorkspaceController';

export interface ChainWorkspaceProps {
  chainId: string;
  document: CallChainDoc;
  project?: string;
  uri?: string;
  urlState: ChainUrlState;
  defaultView: ChainView;
  defaultEvidence: ChainEvidenceMode | undefined;
  initialKeyNodeTags: ReadonlySet<string>;
  currentHref: string;
  onUrlPatch: (patch: ChainUrlPatch) => void;
  onDefaultViewChange: (view: ChainView) => void;
  onDefaultEvidenceChange: (
    evidence: ChainEvidenceMode | undefined
  ) => void;
  onKeyNodeTagsChange: (tags: ReadonlySet<string>) => void;
  codeLogicProjection?: CodeLogicProjectionPayload | null;
}

export interface CodeLogicProjectionPayload {
  snapshotId: string;
  snapshot: AnalysisSnapshot;
  behaviorModel: BehaviorModel;
  scenarios: Scenario[];
}

const DEFAULT_VISIBLE_RANGE: ChainVisibleRange = {
  startIndex: 0,
  endIndex: 0,
};

function selectedTitle(instance: ChainInstance | null): string {
  if (!instance) return '未选择节点';
  return instance.kind === 'entry'
    ? instance.entry.handler
    : instance.node.call || '未命名调用';
}

function selectedSubtitle(instance: ChainInstance | null): string | undefined {
  if (!instance) return undefined;
  return instance.kind === 'entry' ? instance.entry.file : instance.node.file;
}

function ChainWorkspaceContent({
  chainId,
  document,
  project,
  uri,
  urlState,
  defaultView,
  defaultEvidence,
  initialKeyNodeTags,
  currentHref,
  onUrlPatch,
  onDefaultViewChange,
  onDefaultEvidenceChange,
  onKeyNodeTagsChange,
  codeLogicProjection = null,
}: ChainWorkspaceProps) {
  // 树视图的展开状态托管在 workspace 层，stage 重挂载树时不会丢失。
  const [expandedIds, setExpandedIds] = useState<ReadonlySet<string>>(
    () => new Set(['entry'])
  );
  const handleExpandedIdsChange = useCallback(
    (updater: (current: ReadonlySet<string>) => ReadonlySet<string>) =>
      setExpandedIds(updater),
    []
  );
  const controller = useChainWorkspaceController({
    documentKey: chainId,
    document,
    routeContext: { project, uri },
    urlState,
    defaultView,
    defaultEvidence,
    initialKeyNodeTags,
    onUrlPatch,
    onDefaultViewChange,
    onDefaultEvidenceChange,
    onKeyNodeTagsChange,
    expandedIds,
    onExpandedIdsChange: handleExpandedIdsChange,
  });
  const requestedSelectionId = resolveChainSelection(
    controller.model,
    urlState.node,
    urlState.nodeHash
  ).instanceId;
  const { copy } = useCopyToClipboard();
  const { showToast } = useCopyToast();
  const {
    loaded: favoritesLoaded,
    isFavorited,
    isFavoritePending,
    toggleFavorite,
  } = useFavorites();
  const treeRef = useRef<ChainTreeViewHandle>(null);
  const evidenceButtonRef = useRef<HTMLButtonElement>(null);
  const evidenceRegionRef = useRef<HTMLDivElement>(null);
  const moreButtonRef = useRef<HTMLButtonElement>(null);
  const pendingTreeLocateRef = useRef<string | null>(null);
  const previousSelectedRef = useRef<string | null>(null);
  const previousViewRef = useRef<ChainView | null>(null);
  useEffect(() => {
    previousViewRef.current = controller.view;
  }, [controller.view]);
  const [visibleRange, setVisibleRange] = useState<ChainVisibleRange>(
    DEFAULT_VISIBLE_RANGE
  );
  const [inspectorTab, setInspectorTab] =
    useState<EvidenceInspectorTab>('evidence');
  const [evidenceOpen, setEvidenceOpen] = useState(false);
  const [playing, setPlaying] = useState(false);
  const [ide, setIde] = useState<IDEType>('cursor');
  const [favoriteError, setFavoriteError] = useState<string | null>(null);
  const [copyError, setCopyError] = useState<string | null>(null);

  useEffect(() => {
    let active = true;
    void loadConfiguredIDE().then((configuredIde) => {
      if (active) setIde(configuredIde);
    });
    return () => {
      active = false;
    };
  }, []);

  const scenarioSession = useScenarioSession({
    snapshotId: codeLogicProjection?.snapshotId ?? 'order-processing',
    scenarios: codeLogicProjection?.scenarios ?? [],
  });
  const stopPlayback = scenarioSession.stopPlayback;
  useEffect(() => {
    if (!playing) stopPlayback();
  }, [playing, stopPlayback]);

  const pseudocodeBlocks = useMemo(
    () =>
      codeLogicProjection
        ? projectPseudocode({
            snapshot: codeLogicProjection.snapshot,
            behaviorModel: codeLogicProjection.behaviorModel,
          })
        : [],
    [codeLogicProjection]
  );
  const pseudocodeBlockById = useMemo(
    () => new Map(pseudocodeBlocks.map((block) => [block.id, block])),
    [pseudocodeBlocks]
  );
  // 以被调方法（targetMethodId）为键：树节点的 methodHash 对应 callee，不是块所在的 caller。
  const callSiteIdByMethodId = useMemo(() => {
    const map = new Map<string, string>();
    for (const block of pseudocodeBlocks) {
      const callee = block.targetMethodId;
      if (block.callSiteId && callee && !map.has(callee)) {
        map.set(callee, block.callSiteId);
      }
    }
    return map;
  }, [pseudocodeBlocks]);

  const locateInstanceByMethodHash = useCallback(
    (methodHash: string) => {
      const instanceIds = controller.model.instancesByMethodHash.get(methodHash);
      const targetId = instanceIds?.[0];
      if (!targetId) return;
      if (targetId === controller.selectedInstanceId) return;
      const instance = controller.model.instancesById.get(targetId);
      if (!instance) return;
      // Reflect cross-view location in local selection without rewriting the URL node.
      controller.selectInstanceSilently(targetId, instance);
    },
    [controller]
  );

  const handlePseudocodeSelect = useCallback(
    (blockId: string) => {
      const block = pseudocodeBlockById.get(blockId);
      if (!block) return;
      locateInstanceByMethodHash(block.targetMethodId ?? block.methodId);
      if (block.evidenceIds.length > 0) openInspectorLatestRef.current('evidence');
    },
    [locateInstanceByMethodHash, pseudocodeBlockById]
  );

  useEffect(() => {
    const selectedId = controller.selectedInstanceId;
    if (!selectedId) return;
    if (
      previousSelectedRef.current === null &&
      requestedSelectionId &&
      requestedSelectionId !== selectedId
    ) {
      return;
    }
    const selectionChanged = previousSelectedRef.current !== selectedId;

    if (selectionChanged) {
      previousSelectedRef.current = selectedId;
      if (controller.view === 'tree') {
        pendingTreeLocateRef.current = selectedId;
        if (
          controller.projection.visibleIds.has(selectedId) &&
          treeRef.current
        ) {
          treeRef.current.scrollToInstance(selectedId);
          pendingTreeLocateRef.current = null;
        }
      } else {
        pendingTreeLocateRef.current = selectedId;
      }
      return;
    }

    const pendingId = pendingTreeLocateRef.current;
    if (
      controller.view === 'tree' &&
      pendingId &&
      controller.projection.visibleIds.has(pendingId) &&
      treeRef.current
    ) {
      treeRef.current.scrollToInstance(pendingId);
      pendingTreeLocateRef.current = null;
    }
  }, [
    controller.projection.visibleIds,
    controller.selectedInstanceId,
    controller.view,
    requestedSelectionId,
  ]);

  const availableTags = useMemo(() => Array.from(VALID_TAGS).sort(), []);
  const openInspectorLatestRef = useRef<(tab: EvidenceInspectorTab) => void>(() => undefined);
  const applyEvidenceState = useCallback(
    (next: ChainEvidenceUiState) => {
      setEvidenceOpen(next.open);
      if (controller.evidence !== next.mode) controller.setEvidence(next.mode);
    },
    [controller]
  );
  const applyEvidenceAction = useCallback(
    (action: ChainEvidenceAction) => {
      applyEvidenceState(
        reduceChainEvidenceState(
          controller.view,
          { mode: controller.evidence, open: evidenceOpen },
          action
        )
      );
    },
    [applyEvidenceState, controller.evidence, controller.view, evidenceOpen]
  );
  const openInspector = useCallback(
    (tab: EvidenceInspectorTab) => {
      setInspectorTab(tab);
      applyEvidenceAction('open');
      if (controller.view === 'tree' && controller.evidence === 'pinned') {
        window.requestAnimationFrame(() => {
          evidenceRegionRef.current
            ?.querySelector<HTMLElement>('[role="tab"][aria-selected="true"]')
            ?.focus();
        });
      }
    },
    [applyEvidenceAction, controller.evidence, controller.view]
  );
  useEffect(() => {
    // eslint-disable-next-line react-hooks/immutability -- latest-callback ref must be synced after render commits.
    openInspectorLatestRef.current = openInspector;
  }, [openInspector]);
  const selectAndLocate = useCallback(
    (instanceId: string) => controller.selectInstance(instanceId),
    [controller]
  );
  const clearActiveFilters = useCallback(() => {
    controller.setQuery('');
    controller.setIncludeTags(new Set());
    controller.setExcludeTags(new Set());
    controller.setKeyNodeOnly(false);
  }, [controller]);
  const toggleMethodFavorite = useCallback(
    (instance: ChainInstance) => {
      const methodHash = instance.methodHash;
      if (!methodHash) return;
      const methodProject = instance.sourceProject ?? project;
      const method =
        instance.kind === 'entry' ? instance.entry.handler : instance.node.call;
      const file =
        instance.kind === 'entry' ? instance.entry.file : instance.node.file;
      const encodedHash = encodeURIComponent(methodHash);
      const href = methodProject
        ? `/chain/${encodedHash}?project=${encodeURIComponent(methodProject)}`
        : `/chain/${encodedHash}`;
      setFavoriteError(null);
      void Promise.resolve(
        toggleFavorite({
          id: buildFavoriteId('method', methodHash, methodProject),
          type: 'method',
          title: method,
          subtitle: file,
          href,
        })
      ).catch((reason) => {
        setFavoriteError(
          reason instanceof Error ? reason.message : '收藏操作失败'
        );
      });
    },
    [project, toggleFavorite]
  );
  const copyYaml = useCallback(() => {
    setCopyError(null);
    void copyChainYaml(controller.document)
      .then(() => showToast('YAML'))
      .catch(() => setCopyError('复制失败，请检查浏览器权限'));
  }, [controller.document, showToast]);

  const filters = (
    <ChainFilterPopover
      query={controller.query}
      includeTags={controller.includeTags}
      excludeTags={controller.excludeTags}
      keyNodeOnly={controller.keyNodeOnly}
      keyNodeTags={controller.keyNodeTags}
      availableTags={availableTags}
      currentMatchIndex={controller.currentMatchIndex}
      matchCount={controller.projection.matchedIds.size}
      onQueryChange={controller.setQuery}
      onIncludeTagsChange={controller.setIncludeTags}
      onExcludeTagsChange={controller.setExcludeTags}
      onKeyNodeOnlyChange={controller.setKeyNodeOnly}
      onKeyNodeTagsChange={controller.setKeyNodeTags}
      onClearActiveFilters={clearActiveFilters}
      onExpandAll={controller.expandAll}
      onCollapseAll={controller.collapseAll}
      onNextMatch={controller.goToNextMatch}
      onPreviousMatch={controller.goToPreviousMatch}
    />
  );

  const selectedInstance = controller.selectedInstance;
  const selectedMethodProject = selectedInstance?.sourceProject ?? project;
  const pseudocodeSelectedBlockId = useMemo(() => {
    if (!selectedInstance || selectedInstance.kind !== 'call') return null;
    const callSiteId = callSiteIdByMethodId.get(selectedInstance.methodHash ?? '');
    if (!callSiteId) return null;
    const block = pseudocodeBlocks.find(
      (candidate) => candidate.callSiteId === callSiteId
    );
    return block?.id ?? null;
  }, [callSiteIdByMethodId, pseudocodeBlocks, selectedInstance]);
  const selectedMethodFavoriteId = (methodHash: string) =>
    buildFavoriteId('method', methodHash, selectedMethodProject);
  const chainFavoriteId = buildFavoriteId('chain', chainId, project);
  const evidenceContent = (
    <ChainEvidenceContent
      tab="evidence"
      instance={selectedInstance}
      model={controller.model}
      ide={ide}
      summary={controller.document.summary}
      summaryPending={controller.summaryPending}
      summaryError={controller.summaryError}
      onGenerateSummary={controller.generateSummary}
      document={controller.document}
      onDocumentChange={controller.replaceDocument}
      isMethodFavorited={(methodHash) =>
        isFavorited(selectedMethodFavoriteId(methodHash))
      }
      methodFavoriteReady={favoritesLoaded}
      isMethodFavoritePending={(methodHash) =>
        isFavoritePending(selectedMethodFavoriteId(methodHash))
      }
      onToggleMethodFavorite={toggleMethodFavorite}
    />
  );
  const detailsContent = (
    <ChainEvidenceContent
      tab="details"
      instance={selectedInstance}
      model={controller.model}
      ide={ide}
      summary={controller.document.summary}
      summaryPending={controller.summaryPending}
      summaryError={controller.summaryError}
      onGenerateSummary={controller.generateSummary}
      document={controller.document}
      onDocumentChange={controller.replaceDocument}
      isMethodFavorited={(methodHash) =>
        isFavorited(selectedMethodFavoriteId(methodHash))
      }
      methodFavoriteReady={favoritesLoaded}
      isMethodFavoritePending={(methodHash) =>
        isFavoritePending(selectedMethodFavoriteId(methodHash))
      }
      onToggleMethodFavorite={toggleMethodFavorite}
    />
  );
  const summaryContent = (
    <ChainEvidenceContent
      tab="summary"
      instance={selectedInstance}
      model={controller.model}
      ide={ide}
      summary={controller.document.summary}
      summaryPending={controller.summaryPending}
      summaryError={controller.summaryError}
      onGenerateSummary={controller.generateSummary}
      document={controller.document}
      onDocumentChange={controller.replaceDocument}
      isMethodFavorited={(methodHash) =>
        isFavorited(selectedMethodFavoriteId(methodHash))
      }
      methodFavoriteReady={favoritesLoaded}
      isMethodFavoritePending={(methodHash) =>
        isFavoritePending(selectedMethodFavoriteId(methodHash))
      }
      onToggleMethodFavorite={toggleMethodFavorite}
    />
  );

  const pseudocodeEverVisited =
    controller.view === 'pseudocode' ||
    controller.split !== undefined ||
    previousViewRef.current === 'pseudocode';
  const hasCodeLogic = Boolean(codeLogicProjection);
  const codeLogicStageActive = hasCodeLogic && pseudocodeEverVisited;

  // 投影加载完成前访问过伪代码/分屏，加载完成后恢复对应布局。
  const restoredProjectionRef = useRef(false);
  useEffect(() => {
    if (!codeLogicProjection || restoredProjectionRef.current) return;
    restoredProjectionRef.current = true;
    if (controller.view === 'pseudocode') return;
    if (controller.split !== undefined) {
      // 分屏因视口变窄退化为单视图时，保持默认主视图，不回切到伪代码。
      if (resolveStageMode(controller.view, controller.split, readChainViewportWidth()) !== 'single') {
        controller.setView('pseudocode');
      }
    } else if (previousViewRef.current === 'pseudocode') {
      controller.setView('pseudocode');
      controller.setSplit(undefined);
    }
  }, [codeLogicProjection, controller]);

  const treeCanvas = (
    <div className="relative flex h-full min-h-[520px] min-w-0">
      <div className="chain-tree-canvas min-w-0 flex-1">
        <ChainTreeView
          ref={treeRef}
          model={controller.model}
          projection={controller.projection}
          selectedInstanceId={controller.selectedInstanceId}
          ide={ide}
          query={controller.query}
          onSelect={controller.selectInstance}
          onExpandedChange={controller.setExpanded}
          onVisibleRangeChange={setVisibleRange}
        />
      </div>
      <div className="chain-minimap-overlay absolute inset-y-0 right-0 z-10 flex w-4 justify-center py-2">
        <TraceMinimap
          model={controller.model}
          projection={controller.projection}
          selectedInstanceId={controller.selectedInstanceId}
          visibleRange={visibleRange}
          onLocate={selectAndLocate}
        />
      </div>
    </div>
  );
  const topologyCanvas = (
    <ChainTopologyView
      model={controller.model}
      projection={controller.projection}
      selectedInstanceId={controller.selectedInstanceId}
      onSelect={controller.selectInstance}
      onNarrowFilters={() => controller.setView('tree')}
      onBackToTree={() => controller.setView('tree')}
    />
  );

  const commandBar = (
    <ChainCommandBar
      title={controller.document.entry.handler}
      description={controller.document.entry.description}
      project={project}
      uri={uri}
      entryType={controller.document.entry.type}
      methodHash={controller.document.entry.methodHash}
      view={controller.view}
      split={controller.split}
      evidencePinned={controller.evidence === 'pinned'}
      evidenceButtonRef={evidenceButtonRef}
      moreButtonRef={moreButtonRef}
      favoritePressed={isFavorited(chainFavoriteId)}
      favoritePending={isFavoritePending(chainFavoriteId)}
      favoriteReady={favoritesLoaded}
      summaryPending={controller.summaryPending}
      filters={filters}
      onViewChange={controller.setView}
      onSplitChange={codeLogicProjection ? controller.setSplit : undefined}
      onOpenEvidence={() => openInspector('evidence')}
      onToggleFavorite={() => {
        setFavoriteError(null);
        void Promise.resolve(
          toggleFavorite({
            id: chainFavoriteId,
            type: 'chain',
            title: controller.document.entry.handler,
            subtitle: uri || project || undefined,
            href: currentHref,
          })
        ).catch((reason) => {
          setFavoriteError(
            reason instanceof Error ? reason.message : '收藏操作失败'
          );
        });
      }}
      onGenerateSummary={() => {
        openInspector('summary');
        void controller.generateSummary();
      }}
      onViewYaml={() => controller.setPanel('yaml')}
      onCopyLink={() => {
        setCopyError(null);
        void copy(currentHref).catch(() =>
          setCopyError('复制失败，请检查浏览器权限')
        );
      }}
      onCopyYaml={copyYaml}
      onDownloadYaml={() => downloadChainYaml(controller.document)}
    />
  );

  const hasActiveFilters =
    Boolean(controller.query.trim()) ||
    controller.includeTags.size > 0 ||
    controller.excludeTags.size > 0 ||
    controller.keyNodeOnly;
  const hasDownstreamCalls = controller.model.preorderIds.length > 1;
  const hasNoFilterMatches =
    hasDownstreamCalls &&
    hasActiveFilters &&
    controller.model.preorderIds.length - controller.projection.hiddenCount <= 1;
  const workspaceContent = (
    <div
      role="region"
      aria-label="调用链内容"
      className="flex h-full min-h-[520px] min-w-0 flex-col"
    >
      <EvidenceRibbon
        model={controller.model}
        summary={controller.document.summary}
        onOpenInspector={openInspector}
      />
      {favoriteError ? (
        <p
          role="alert"
          className="m-2 rounded border border-[var(--risk)]/30 bg-[var(--risk)]/10 px-3 py-2 text-xs text-[var(--risk)]"
        >
          {favoriteError}
        </p>
      ) : null}
      {copyError ? (
        <p
          role="alert"
          className="m-2 rounded border border-[var(--risk)]/30 bg-[var(--risk)]/10 px-3 py-2 text-xs text-[var(--risk)]"
        >
          {copyError}
        </p>
      ) : null}
      {controller.selectionNotice ? (
        <p
          role="status"
          className="m-2 rounded border border-amber-500/30 bg-amber-500/10 px-3 py-2 text-xs text-amber-200"
        >
          {controller.selectionNotice}
        </p>
      ) : null}
      {!hasDownstreamCalls ? (
        <div role="status" className="m-3 rounded border p-4 text-sm">
          当前入口没有可展示的下游调用
        </div>
      ) : null}
      {hasNoFilterMatches ? (
        <div role="status" className="m-3 rounded border p-4 text-sm">
          <p>没有符合当前条件的调用节点</p>
          <button type="button" onClick={clearActiveFilters}>
            清除全部筛选
          </button>
        </div>
      ) : null}
      <div className="relative min-h-0 flex-1 overflow-hidden">
        <ChainStage
          view={controller.view}
          split={controller.split}
          tree={treeCanvas}
          topology={topologyCanvas}
          pseudocode={
            hasCodeLogic ? (
              <div className="flex h-full min-h-[520px] min-w-0 flex-col">
                <ScenarioControls
                  scenarios={codeLogicProjection?.scenarios ?? []}
                  scenarioId={scenarioSession.scenarioId}
                  runState={scenarioSession.runState}
                  outcome={scenarioSession.trace?.outcome ?? null}
                  error={scenarioSession.error}
                  playing={playing}
                  onSelectScenario={scenarioSession.selectScenario}
                  onRun={() => void scenarioSession.runScenario()}
                  onReset={() => {
                    setPlaying(false);
                    scenarioSession.resetRun();
                  }}
                  onPlay={() => {
                    scenarioSession.startPlayback();
                    setPlaying(true);
                  }}
                  onStop={() => {
                    setPlaying(false);
                    scenarioSession.stopPlayback();
                  }}
                />
                <div className="min-h-0 flex-1">
                  <PseudocodeView
                    blocks={pseudocodeBlocks}
                    selectedBlockId={pseudocodeSelectedBlockId}
                    onSelect={handlePseudocodeSelect}
                    executedStatementIds={
                      scenarioSession.executedStatementIds.size > 0
                        ? new Set(scenarioSession.executedStatementIds)
                        : undefined
                    }
                    playheadStatementId={scenarioSession.playheadStatementId}
                    playheadCallSiteId={scenarioSession.playheadCallSiteId}
                  />
                </div>
              </div>
            ) : undefined
          }
          pseudocodeResident={codeLogicStageActive}
        />
      </div>
    </div>
  );

  return (
    <>
      <ChainWorkbenchShell
        view={controller.view}
        split={codeLogicProjection ? controller.split : undefined}
        evidenceMode={controller.evidence}
        evidenceOpen={evidenceOpen}
        evidenceTriggerRef={evidenceButtonRef}
        evidenceRegionRef={evidenceRegionRef}
        onEvidenceStateChange={applyEvidenceState}
        header={commandBar}
        evidence={
          <EvidenceInspector
            title={selectedTitle(selectedInstance)}
            subtitle={selectedSubtitle(selectedInstance)}
            activeTab={inspectorTab}
            collapsed={false}
            showCollapseAction={false}
            onTabChange={setInspectorTab}
            onCollapsedChange={() => undefined}
            evidence={evidenceContent}
            details={detailsContent}
            summary={summaryContent}
          />
        }
      >
        {workspaceContent}
      </ChainWorkbenchShell>
      <ChainYamlDrawer
        open={controller.panel === 'yaml'}
        document={controller.document}
        onClose={() => controller.setPanel(undefined)}
        returnFocusRef={moreButtonRef}
      />
    </>
  );
}

export function ChainWorkspace(props: ChainWorkspaceProps) {
  return (
    <CopyToastProvider>
      <ChainWorkspaceContent {...props} />
    </CopyToastProvider>
  );
}
