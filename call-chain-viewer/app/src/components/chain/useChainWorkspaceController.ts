'use client';

import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { normalizeCallChain, resolveChainSelection } from '@/lib/chain-model';
import {
  deriveChainProjection,
  getAncestorInstanceIds,
} from '@/lib/chain-projection';
import type { CallChainDoc } from '@/types/dsl';
import type {
  ChainInstance,
  ChainInstanceId,
  ChainProjection,
  ChainRouteContext,
  NormalizedChain,
} from '@/types/chain-workspace';
import type {
  ChainEvidenceMode,
  ChainPanel,
  ChainSplitView,
  ChainUrlPatch,
  ChainUrlState,
  ChainView,
} from '@/lib/chain-url-state';

export interface ChainWorkspaceControllerOptions {
  documentKey: string;
  document: CallChainDoc;
  routeContext: ChainRouteContext;
  urlState: ChainUrlState;
  defaultView: ChainView;
  defaultEvidence: ChainEvidenceMode | undefined;
  initialKeyNodeTags: ReadonlySet<string>;
  onUrlPatch: (patch: ChainUrlPatch) => void;
  onDefaultViewChange: (view: ChainView) => void;
  onDefaultEvidenceChange: (
    evidence: ChainEvidenceMode | undefined,
  ) => void;
  onKeyNodeTagsChange: (tags: ReadonlySet<string>) => void;
  expandedIds?: ReadonlySet<ChainInstanceId>;
  onExpandedIdsChange?: (
    updater: (
      current: ReadonlySet<ChainInstanceId>
    ) => ReadonlySet<ChainInstanceId>
  ) => void;
}

export interface ChainWorkspaceController {
  document: CallChainDoc;
  model: NormalizedChain;
  projection: ChainProjection;
  selectedInstanceId: ChainInstanceId | null;
  selectedInstance: ChainInstance | null;
  selectionNotice: string | null;
  expandedIds: ReadonlySet<ChainInstanceId>;
  query: string;
  includeTags: ReadonlySet<string>;
  excludeTags: ReadonlySet<string>;
  keyNodeOnly: boolean;
  keyNodeTags: ReadonlySet<string>;
  currentMatchIndex: number;
  view: ChainView;
  split: ChainSplitView | undefined;
  panel: ChainPanel | undefined;
  evidence: ChainEvidenceMode | undefined;
  summaryPending: boolean;
  summaryError: string | null;
  replaceDocument: (document: CallChainDoc) => void;
  generateSummary: () => Promise<void>;
  selectInstance: (instanceId: ChainInstanceId) => void;
  selectInstanceSilently: (
    instanceId: ChainInstanceId,
    instance: ChainInstance
  ) => void;
  setExpanded: (instanceId: ChainInstanceId, expanded: boolean) => void;
  expandAll: () => void;
  collapseAll: () => void;
  setQuery: (query: string) => void;
  setIncludeTags: (tags: ReadonlySet<string>) => void;
  setExcludeTags: (tags: ReadonlySet<string>) => void;
  setKeyNodeOnly: (enabled: boolean) => void;
  setKeyNodeTags: (tags: ReadonlySet<string>) => void;
  goToNextMatch: () => void;
  goToPreviousMatch: () => void;
  setView: (view: ChainView) => void;
  setSplit: (split: ChainSplitView | undefined) => void;
  setPanel: (panel: ChainPanel | undefined) => void;
  setEvidence: (evidence: ChainEvidenceMode | undefined) => void;
}

const NOTICE = '链路已变化，原选中节点无法唯一恢复';

export function useChainWorkspaceController(
  options: ChainWorkspaceControllerOptions
): ChainWorkspaceController {
  const [document, setDocument] = useState(options.document);
  const [internalExpandedIds, setInternalExpandedIds] = useState<
    ReadonlySet<ChainInstanceId>
  >(() => new Set(['entry']));
  // 展开状态可由上层托管（如跨 stage 重挂载保留），未托管时回退到内部状态。
  const expandedIds = options.expandedIds ?? internalExpandedIds;
  const [query, setQueryState] = useState(options.urlState.query);
  const [includeTags, setIncludeTagsState] = useState<ReadonlySet<string>>(
    new Set()
  );
  const [excludeTags, setExcludeTagsState] = useState<ReadonlySet<string>>(
    new Set()
  );
  const [keyNodeOnly, setKeyNodeOnlyState] = useState(false);
  const [keyNodeTags, setKeyNodeTagsState] = useState<ReadonlySet<string>>(
    () => new Set(options.initialKeyNodeTags)
  );
  const [view, setViewState] = useState<ChainView>(
    options.urlState.view ?? options.defaultView
  );
  const [split, setSplitState] = useState<ChainSplitView | undefined>(
    options.urlState.split
  );
  const [panel, setPanelState] = useState<ChainPanel | undefined>(
    options.urlState.panel
  );
  const [evidence, setEvidenceState] = useState<ChainEvidenceMode | undefined>(
    options.urlState.evidence ?? options.defaultEvidence
  );
  const [selectedInstanceId, setSelectedInstanceId] =
    useState<ChainInstanceId | null>('entry');
  const [selectionNotice, setSelectionNotice] = useState<string | null>(null);
  const [currentMatchIndex, setCurrentMatchIndex] = useState(0);
  const [summaryPending, setSummaryPending] = useState(false);
  const [summaryError, setSummaryError] = useState<string | null>(null);
  // 通过 ref 转发，保证 applyExpandedIds 身份稳定：options 是每次渲染新建的
  // 对象，若直接依赖它会让下游 effect 每次渲染都重跑，与 setState 形成无限循环。
  const expandedIdsChangeRef = useRef(options.onExpandedIdsChange);
  useEffect(() => {
    expandedIdsChangeRef.current = options.onExpandedIdsChange;
  }, [options.onExpandedIdsChange]);
  const applyExpandedIds = useCallback(
    (
      updater: (
        current: ReadonlySet<ChainInstanceId>
      ) => ReadonlySet<ChainInstanceId>
    ) => {
      const onChange = expandedIdsChangeRef.current;
      if (onChange) {
        onChange(updater);
      } else {
        setInternalExpandedIds(updater);
      }
    },
    []
  );
  const documentKeyRef = useRef(options.documentKey);
  const externalDocumentRef = useRef(options.document);
  const documentRevisionRef = useRef(0);
  const summaryRequestRef = useRef(0);
  const summaryPendingRef = useRef(false);
  const evidenceUrlRef = useRef(options.urlState.evidence);
  const routeProject = options.routeContext.project;
  const routeUri = options.routeContext.uri;
  const awaitingExternalDocumentSync =
    options.document !== externalDocumentRef.current;
  const model = useMemo(
    () =>
      normalizeCallChain(document, { project: routeProject, uri: routeUri }),
    [document, routeProject, routeUri]
  );

  useEffect(() => {
    if (documentKeyRef.current === options.documentKey) {
      if (options.document === externalDocumentRef.current) return;
      externalDocumentRef.current = options.document;
      documentRevisionRef.current += 1;
      setDocument(options.document);
      return;
    }

    documentKeyRef.current = options.documentKey;
    externalDocumentRef.current = options.document;
    documentRevisionRef.current += 1;
    setDocument(options.document);
    setQueryState(options.urlState.query);
    setPanelState(options.urlState.panel);
    setEvidenceState(options.urlState.evidence ?? options.defaultEvidence);
    evidenceUrlRef.current = options.urlState.evidence;
    setCurrentMatchIndex(0);
    applyExpandedIds(() => new Set(['entry']));
    setIncludeTagsState(new Set());
    setExcludeTagsState(new Set());
    setKeyNodeOnlyState(false);
    setSummaryError(null);
  }, [
    applyExpandedIds,
    options.document,
    options.documentKey,
    options.defaultEvidence,
    options.urlState.evidence,
    options.urlState.panel,
    options.urlState.query,
  ]);

  useEffect(() => {
    const nextView = options.urlState.view ?? options.defaultView;
    setViewState(nextView);
    setSplitState(options.urlState.split);
    setQueryState(options.urlState.query);
    setPanelState(options.urlState.panel);
  }, [
    options.defaultView,
    options.urlState.panel,
    options.urlState.query,
    options.urlState.split,
    options.urlState.view,
  ]);

  useEffect(() => {
    if (evidenceUrlRef.current === options.urlState.evidence) return;
    evidenceUrlRef.current = options.urlState.evidence;
    setEvidenceState(options.urlState.evidence);
  }, [options.urlState.evidence]);

  useEffect(() => {
    if (awaitingExternalDocumentSync) return;
    const defaults = new Set<ChainInstanceId>(['entry']);
    for (const id of model.preorderIds) {
      const instance = model.instancesById.get(id);
      if (instance && instance.depth < 3) defaults.add(id);
    }
    const resolution = resolveChainSelection(
      model,
      options.urlState.node,
      options.urlState.nodeHash
    );
    applyExpandedIds((current) => {
      const next = current.size > 1 ? new Set(current) : defaults;
      if (resolution.instanceId) {
        for (const ancestorId of getAncestorInstanceIds(
          model,
          resolution.instanceId
        )) {
          next.add(ancestorId);
        }
      }
      return next;
    });
    if (resolution.instanceId) {
      setSelectedInstanceId(resolution.instanceId);
      setSelectionNotice(null);
    } else {
      setSelectedInstanceId('entry');
      setSelectionNotice(NOTICE);
    }
  }, [
    applyExpandedIds,
    awaitingExternalDocumentSync,
    model,
    options.urlState.node,
    options.urlState.nodeHash,
  ]);

  const projection = useMemo(
    () =>
      deriveChainProjection(model, {
        expandedIds,
        query,
        includeTags,
        excludeTags,
        keyNodeOnly,
        keyNodeTags,
      }),
    [
      excludeTags,
      expandedIds,
      includeTags,
      keyNodeOnly,
      keyNodeTags,
      model,
      query,
    ]
  );

  useEffect(() => setCurrentMatchIndex(0), [projection.matchedIds, query]);

  const selectInstance = useCallback(
    (instanceId: ChainInstanceId) => {
      const instance = model.instancesById.get(instanceId);
      if (!instance) return;
      setSelectedInstanceId(instanceId);
      setSelectionNotice(null);
      options.onUrlPatch({
        node: instanceId,
        nodeHash:
          instance.kind === 'call'
            ? (instance.methodHash ?? null)
            : (model.entry.methodHash ?? null),
      });
    },
    [model, options]
  );
  // Cross-view location updates the shared selection without rewriting the URL node.
  const selectInstanceSilently = useCallback(
    (instanceId: ChainInstanceId, instance: ChainInstance) => {
      if (!model.instancesById.has(instanceId)) return;
      void instance;
      setSelectedInstanceId(instanceId);
      setSelectionNotice(null);
    },
    [model]
  );
  const setView = useCallback(
    (next: ChainView) => {
      setViewState(next);
      options.onUrlPatch({ view: next });
      options.onDefaultViewChange(next);
    },
    [options]
  );
  const setSplit = useCallback(
    (next: ChainSplitView | undefined) => {
      setSplitState(next);
      options.onUrlPatch({ split: next ?? null });
    },
    [options]
  );
  const setPanel = useCallback(
    (next: ChainPanel | undefined) => {
      setPanelState(next);
      options.onUrlPatch({ panel: next ?? null });
    },
    [options]
  );
  const setEvidence = useCallback(
    (next: ChainEvidenceMode | undefined) => {
      setEvidenceState(next);
      options.onUrlPatch({ evidence: next ?? null });
      options.onDefaultEvidenceChange(next);
    },
    [options]
  );
  const setQuery = useCallback(
    (next: string) => {
      setQueryState(next);
      setCurrentMatchIndex(0);
      options.onUrlPatch({ q: next });
    },
    [options]
  );
  const setKeyNodeTags = useCallback(
    (tags: ReadonlySet<string>) => {
      const copy = new Set(tags);
      setKeyNodeTagsState(copy);
      options.onKeyNodeTagsChange(copy);
    },
    [options]
  );
  const replaceDocument = useCallback((next: CallChainDoc) => {
    documentRevisionRef.current += 1;
    setDocument(next);
  }, []);
  const generateSummary = useCallback(async () => {
    if (summaryPendingRef.current) return;
    summaryPendingRef.current = true;
    const requestToken = summaryRequestRef.current + 1;
    summaryRequestRef.current = requestToken;
    const requestDocument = document;
    const requestRevision = documentRevisionRef.current;
    const requestDocumentKey = documentKeyRef.current;
    setSummaryPending(true);
    setSummaryError(null);

    try {
      const response = await fetch('/api/summary', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ chain: requestDocument }),
      });
      const payload: unknown = await response.json().catch(() => null);
      if (
        requestToken !== summaryRequestRef.current
        || requestRevision !== documentRevisionRef.current
        || requestDocumentKey !== documentKeyRef.current
      ) {
        return;
      }
      const summary = typeof payload === 'object' && payload !== null
        && 'summary' in payload && typeof payload.summary === 'string'
        ? payload.summary
        : null;
      if (!response.ok || summary === null) {
        const message = typeof payload === 'object' && payload !== null
          && 'error' in payload && typeof payload.error === 'string'
          ? payload.error
          : '摘要服务暂不可用';
        throw new Error(message);
      }
      setDocument((current) => current === requestDocument
        ? { ...current, summary }
        : current);
    } catch (error) {
      if (
        requestToken === summaryRequestRef.current
        && requestRevision === documentRevisionRef.current
        && requestDocumentKey === documentKeyRef.current
      ) {
        const message = error instanceof Error ? error.message : '摘要服务暂不可用';
        setSummaryError(`摘要生成失败：${message}`);
      }
    } finally {
      if (requestToken === summaryRequestRef.current) {
        summaryPendingRef.current = false;
        setSummaryPending(false);
      }
    }
  }, [document]);
  const setExpanded = useCallback(
    (id: ChainInstanceId, expanded: boolean) =>
      applyExpandedIds((current) => {
        const next = new Set(current);
        if (expanded) next.add(id);
        else next.delete(id);
        return next;
      }),
    [applyExpandedIds]
  );
  const expandAll = useCallback(
    () => applyExpandedIds(() => new Set(model.preorderIds)),
    [applyExpandedIds, model.preorderIds]
  );
  const collapseAll = useCallback(
    () => applyExpandedIds(() => new Set(['entry'])),
    [applyExpandedIds]
  );
  const matches = projection.rows.filter((row) => row.matched);
  const moveMatch = useCallback(
    (delta: number) => {
      if (matches.length === 0) return;
      const nextIndex =
        (currentMatchIndex + delta + matches.length) % matches.length;
      setCurrentMatchIndex(nextIndex);
      selectInstance(matches[nextIndex].instanceId);
    },
    [currentMatchIndex, matches, selectInstance]
  );

  return {
    document,
    model,
    projection,
    selectedInstanceId,
    selectedInstance: selectedInstanceId
      ? (model.instancesById.get(selectedInstanceId) ?? null)
      : null,
    selectionNotice,
    expandedIds,
    query,
    includeTags,
    excludeTags,
    keyNodeOnly,
    keyNodeTags,
    currentMatchIndex,
    view,
    split,
    panel,
    evidence,
    summaryPending,
    summaryError,
    replaceDocument,
    generateSummary,
    selectInstance,
    selectInstanceSilently,
    setExpanded,
    expandAll,
    collapseAll,
    setQuery,
    setIncludeTags: (tags) => setIncludeTagsState(new Set(tags)),
    setExcludeTags: (tags) => setExcludeTagsState(new Set(tags)),
    setKeyNodeOnly: setKeyNodeOnlyState,
    setKeyNodeTags,
    goToNextMatch: () => moveMatch(1),
    goToPreviousMatch: () => moveMatch(-1),
    setView,
    setSplit,
    setPanel,
    setEvidence,
  };
}
